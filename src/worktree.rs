use crate::dag::TicketDag;
use crate::scope::SparseSet;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Metadata for a prepared isolated git worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub ticket_id: String,
    pub branch: String,
    pub path: PathBuf,
}

/// Summary returned after cleaning a ticket's isolated git worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeCleanReport {
    pub ticket_id: String,
    pub branch: String,
    pub path: PathBuf,
    pub worktree_removed: bool,
    pub branch_deleted: bool,
}

#[derive(Debug, Error)]
pub enum WorktreeError {
    #[error("invalid ticket id '{0}': must be non-empty and contain only ASCII letters, digits, '-' or '_'")]
    InvalidTicketId(String),
    #[error("'{0}' is not a git repository")]
    NotGitRepository(String),
    #[error("worktree for ticket '{ticket_id}' already exists at '{path}'")]
    AlreadyExists { ticket_id: String, path: String },
    #[error("no worktree or branch found for ticket '{ticket_id}' at '{path}'")]
    NotFound { ticket_id: String, path: String },
    #[error("filesystem error: {0}")]
    Io(#[from] std::io::Error),
    #[error("git command `{command}` failed: {stderr}")]
    GitCommand { command: String, stderr: String },
}

/// Deterministic manager for isolated per-ticket git worktrees.
#[derive(Debug, Clone)]
pub struct WorktreeManager {
    repo_root: PathBuf,
    worktree_root: PathBuf,
}

impl WorktreeManager {
    pub fn new(repo_root: impl AsRef<Path>, worktree_root: impl AsRef<Path>) -> Self {
        let repo_root = repo_root.as_ref().to_path_buf();
        let wt_raw = worktree_root.as_ref();
        let worktree_root = if wt_raw.is_absolute() {
            wt_raw.to_path_buf()
        } else {
            repo_root.join(wt_raw)
        };
        Self {
            repo_root,
            worktree_root,
        }
    }

    /// Default worktree root (`.prism/worktrees`) under `repo_root`.
    pub fn with_default_root(repo_root: impl AsRef<Path>) -> Self {
        Self::new(repo_root, Path::new(".prism").join("worktrees"))
    }

    /// Folder holding the ticket worktrees and detached checkouts.
    pub fn worktree_root(&self) -> &Path {
        &self.worktree_root
    }

    pub fn worktree_path_for(&self, ticket_id: &str) -> Result<PathBuf, WorktreeError> {
        validate_ticket_id(ticket_id)?;
        let slug = sanitize_slug(ticket_id);
        Ok(self.worktree_root.join(slug))
    }

    pub fn branch_for(&self, ticket_id: &str) -> Result<String, WorktreeError> {
        validate_ticket_id(ticket_id)?;
        Ok(TicketDag::worktree_branch_for(ticket_id))
    }

    /// Create an isolated git worktree and branch for `ticket_id`.
    pub fn prepare(&self, ticket_id: &str) -> Result<WorktreeInfo, WorktreeError> {
        self.prepare_with(ticket_id, None)
    }

    /// [`Self::prepare`], and with a [`SparseSet`] a sparse folder: only the set is checked out
    /// (see [`apply_sparse`]). `None` is exactly today's full folder.
    pub fn prepare_with(
        &self,
        ticket_id: &str,
        sparse: Option<&SparseSet>,
    ) -> Result<WorktreeInfo, WorktreeError> {
        validate_ticket_id(ticket_id)?;
        self.ensure_git_repo()?;

        let path = self.worktree_path_for(ticket_id)?;
        let branch = self.branch_for(ticket_id)?;

        if path.exists() {
            return Err(WorktreeError::AlreadyExists {
                ticket_id: ticket_id.to_string(),
                path: path.display().to_string(),
            });
        }

        std::fs::create_dir_all(&self.worktree_root)?;

        let path_str = path.to_string_lossy().to_string();
        let no_checkout: &[&str] = if sparse.is_some() {
            &["--no-checkout"]
        } else {
            &[]
        };
        let mut args = vec!["worktree", "add"];
        args.extend_from_slice(no_checkout);
        if self.branch_exists(&branch)? {
            args.extend_from_slice(&[&path_str, &branch]);
        } else {
            args.extend_from_slice(&["-b", &branch, &path_str, "HEAD"]);
        }
        self.run_git(&args)?;
        if let Some(set) = sparse {
            if let Err(e) = apply_sparse(&path, set) {
                // A half-made folder would block the next try.
                let _ = self.run_git(&["worktree", "remove", "--force", &path_str]);
                return Err(e);
            }
        }

        Ok(WorktreeInfo {
            ticket_id: ticket_id.to_string(),
            branch,
            path,
        })
    }

    /// Remove the isolated git worktree and delete its branch for `ticket_id`.
    pub fn clean(&self, ticket_id: &str) -> Result<WorktreeCleanReport, WorktreeError> {
        validate_ticket_id(ticket_id)?;
        self.ensure_git_repo()?;

        let path = self.worktree_path_for(ticket_id)?;
        let branch = self.branch_for(ticket_id)?;

        let mut worktree_removed = false;
        if path.exists() {
            let path_str = path.to_string_lossy().to_string();
            self.run_git(&["worktree", "remove", "--force", &path_str])?;
            worktree_removed = true;
        }

        self.run_git(&["worktree", "prune"])?;

        let mut branch_deleted = false;
        if self.branch_exists(&branch)? {
            self.run_git(&["branch", "-D", &branch])?;
            branch_deleted = true;
        }

        if !worktree_removed && !branch_deleted {
            return Err(WorktreeError::NotFound {
                ticket_id: ticket_id.to_string(),
                path: path.display().to_string(),
            });
        }

        Ok(WorktreeCleanReport {
            ticket_id: ticket_id.to_string(),
            branch,
            path,
            worktree_removed,
            branch_deleted,
        })
    }

    fn ensure_git_repo(&self) -> Result<(), WorktreeError> {
        if !crate::gitread::is_repo(&self.repo_root) {
            return Err(WorktreeError::NotGitRepository(
                self.repo_root.display().to_string(),
            ));
        }
        Ok(())
    }

    fn branch_exists(&self, branch: &str) -> Result<bool, WorktreeError> {
        Ok(crate::gitread::branch_exists(&self.repo_root, branch))
    }

    /// Stays the `git` command line: worktree add/remove/prune and branch deletion are writes
    /// that libgit2 handles less completely than git (hooks, sparse and submodule handling).
    fn run_git(&self, args: &[&str]) -> Result<String, WorktreeError> {
        let output = crate::process_util::command("git")
            .args(args)
            .current_dir(&self.repo_root)
            .output()?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(WorktreeError::GitCommand {
                command: format!("git {}", args.join(" ")),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            })
        }
    }
}

/// Turns the freshly added `--no-checkout` folder at `path` into a sparse checkout of `set` and
/// checks it out: `git sparse-checkout set` (cone mode, or pattern mode when the set holds files
/// or name patterns), never the sparse index (libgit2 cannot read it), then `git checkout`.
/// `.prism/` is always part of the set.
pub fn apply_sparse(path: &Path, set: &SparseSet) -> Result<(), WorktreeError> {
    let git = |args: &[&str]| -> Result<(), WorktreeError> {
        let output = crate::process_util::command("git")
            .args(args)
            .current_dir(path)
            .output()?;
        if output.status.success() {
            Ok(())
        } else {
            Err(WorktreeError::GitCommand {
                command: format!("git {}", args.join(" ")),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            })
        }
    };
    let words = set.sparse_checkout_words();
    let mut args = vec!["sparse-checkout", "set"];
    args.extend(words.iter().map(String::as_str));
    git(&args)?;
    // Whatever the user's own `index.sparse` says, this folder keeps a full index.
    git(&["config", "--worktree", "index.sparse", "false"])?;
    git(&["checkout", "-q"])
}

fn validate_ticket_id(ticket_id: &str) -> Result<(), WorktreeError> {
    if ticket_id.is_empty()
        || !ticket_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(WorktreeError::InvalidTicketId(ticket_id.to_string()));
    }
    Ok(())
}

fn sanitize_slug(ticket_id: &str) -> String {
    ticket_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_ticket_ids() {
        let mgr = WorktreeManager::with_default_root("/tmp");
        assert!(matches!(
            mgr.worktree_path_for(""),
            Err(WorktreeError::InvalidTicketId(_))
        ));
        assert!(matches!(
            mgr.worktree_path_for("../escape"),
            Err(WorktreeError::InvalidTicketId(_))
        ));
        assert!(matches!(
            mgr.worktree_path_for("a/b"),
            Err(WorktreeError::InvalidTicketId(_))
        ));
    }

    #[test]
    fn builds_deterministic_branch_and_path() {
        let mgr = WorktreeManager::with_default_root("/repo");
        assert_eq!(mgr.branch_for("T01_core").unwrap(), "prism/wt-t01-core");
        assert_eq!(
            mgr.worktree_path_for("T01_core").unwrap(),
            PathBuf::from("/repo/.prism/worktrees/t01-core")
        );
    }
}
