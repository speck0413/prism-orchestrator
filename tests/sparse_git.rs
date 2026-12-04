//! Sparse-checkout safety of the Git reads and writes, on the kernel-shaped fixture (smaller
//! variant). libgit2 ignores sparse checkout: every file outside the cone looks deleted.

#[path = "support/big_repo.rs"]
mod big_repo;

use big_repo::{generate, git, TempDir};
use prism_core::gitread;
use std::path::Path;

const FILES: usize = 1500;

/// A fixture repository and a sparse ticket folder holding only `drivers/usb/serial` and
/// `include/linux/usb` (cone mode, the way PRISM makes them).
fn sparse_folder() -> (TempDir, std::path::PathBuf) {
    let tmp = TempDir::new("sparse");
    let repo = tmp.path().join("repo");
    generate(&repo, FILES);
    let wt = tmp.path().join("wt");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "--no-checkout",
            "-b",
            "t1",
            wt.to_str().unwrap(),
            "HEAD",
        ],
    );
    git(
        &wt,
        &[
            "sparse-checkout",
            "set",
            "--cone",
            "drivers/usb/serial",
            "include/linux/usb",
        ],
    );
    git(&wt, &["checkout", "-q"]);
    (tmp, wt)
}

fn cli_status(dir: &Path) -> Vec<String> {
    git(dir, &["status", "--porcelain", "--untracked-files=all"])
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn status_in_a_sparse_folder_is_what_git_reports() {
    let (_tmp, wt) = sparse_folder();
    assert!(gitread::is_sparse(&wt));
    assert!(wt.join("include/linux/usb/serial.h").is_file());
    assert!(!wt.join("fs/ext4").exists());

    // Clean folder: nothing. (libgit2 alone reports one deletion per file outside the cone.)
    assert!(gitread::status_entries(&wt, true).unwrap().is_empty());

    std::fs::write(wt.join("drivers/usb/serial/DONE"), "ok\n").unwrap();
    std::fs::write(wt.join("drivers/usb/serial/serial00.c"), "int x;\n").unwrap();
    let ours: Vec<String> = gitread::status_entries(&wt, true)
        .unwrap()
        .iter()
        .map(|e| e.porcelain_line())
        .collect();
    assert_eq!(ours, cli_status(&wt));
    assert_eq!(ours.len(), 2, "{ours:?}");
}

#[test]
fn diff_in_a_sparse_folder_names_only_changed_files() {
    let (_tmp, wt) = sparse_folder();
    assert!(gitread::diff_workdir_patch(&wt).unwrap().is_empty());
    std::fs::write(wt.join("drivers/usb/serial/serial01.c"), "int y;\n").unwrap();
    let patch = gitread::diff_workdir_patch(&wt).unwrap();
    assert_eq!(patch, git(&wt, &["diff"]));
    assert!(patch.contains("serial01.c"));
    assert!(!patch.contains("fs/ext4"), "{patch}");
}

#[test]
fn commit_in_a_sparse_folder_never_removes_a_path_outside_it() {
    let (_tmp, wt) = sparse_folder();
    let before: usize = git(&wt, &["ls-tree", "-r", "--name-only", "HEAD"])
        .lines()
        .count();
    std::fs::write(wt.join("drivers/usb/serial/DONE"), "ok\n").unwrap();
    gitread::commit_all(&wt, "feat: done marker").unwrap();
    let after: usize = git(&wt, &["ls-tree", "-r", "--name-only", "HEAD"])
        .lines()
        .count();
    assert_eq!(after, before + 1, "only the new file may differ");
    let changed = git(&wt, &["diff", "--name-status", "HEAD~1", "HEAD"]);
    assert_eq!(changed.trim(), "A\tdrivers/usb/serial/DONE");
    // Nothing left to commit now.
    assert!(gitread::commit_all(&wt, "again").is_err());
    assert!(cli_status(&wt).is_empty());
}

#[test]
fn a_ticket_branch_made_in_a_sparse_folder_merges_into_the_full_folder() {
    let (tmp, wt) = sparse_folder();
    std::fs::write(wt.join("drivers/usb/serial/DONE"), "ok\n").unwrap();
    gitread::commit_all(&wt, "feat: done marker").unwrap();
    let repo = tmp.path().join("repo");
    git(&repo, &["merge", "--no-edit", "t1"]);
    assert!(repo.join("drivers/usb/serial/DONE").is_file());
    assert!(repo.join("fs/ext4/ext4_00.c").is_file());
    assert!(!gitread::is_sparse(&repo));
}

#[test]
fn a_full_checkout_is_not_sparse() {
    let tmp = TempDir::new("full");
    let repo = tmp.path().join("repo");
    generate(&repo, 200);
    assert!(!gitread::is_sparse(&repo));
}

#[test]
fn renames_and_stray_files_outside_the_set_are_reported_like_git() {
    let (_tmp, wt) = sparse_folder();
    git(
        &wt,
        &[
            "mv",
            "drivers/usb/serial/serial02.c",
            "drivers/usb/serial/serial02_new.c",
        ],
    );
    // An agent wrote a file outside the sparse set: git keeps it out of the commit.
    std::fs::create_dir_all(wt.join("fs/ext4")).unwrap();
    std::fs::write(wt.join("fs/ext4/stray.c"), "int s;\n").unwrap();
    let ours: Vec<String> = gitread::status_entries(&wt, true)
        .unwrap()
        .iter()
        .map(|e| e.porcelain_line())
        .collect();
    assert_eq!(ours, cli_status(&wt));
    assert!(ours
        .iter()
        .any(|l| l.starts_with("R ") && l.contains(" -> ")));
    gitread::commit_all(&wt, "feat: rename").unwrap();
    let tree = git(&wt, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(!tree.contains("fs/ext4/stray.c"));
    assert!(tree.contains("serial02_new.c"));
}

// ---- sparse ticket folders made by PRISM -------------------------------------------------------

use prism_core::scope::{self, Scope};
use prism_core::WorktreeManager;

fn commit_scope(repo: &Path, s: &Scope) {
    scope::save(repo, &s.clone().normalized()).unwrap();
    git(repo, &["add", ".prism"]);
    git(repo, &["commit", "-q", "-m", "scope"]);
}

fn files_on_disk(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                out.push(
                    p.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn a_scoped_ticket_folder_holds_only_the_scope_the_top_level_files_and_prism() {
    let tmp = TempDir::new("sparse-prepare");
    let repo = tmp.path().join("repo");
    generate(&repo, 3000);
    let mut s = Scope::new("usb-serial", vec!["drivers/usb/serial".into()]);
    s.read = vec!["include/linux/usb".into(), "drivers/usb/core".into()];
    s.build = vec!["scripts".into()];
    commit_scope(&repo, &s);
    let all = git(&repo, &["ls-files"]).lines().count();
    let set = s.clone().normalized().sparse_set(&repo);
    assert!(set.is_cone());

    let mgr = WorktreeManager::with_default_root(&repo);
    let info = mgr.prepare_with("T01", Some(&set)).unwrap();
    let on_disk = files_on_disk(&info.path);
    for path in &on_disk {
        assert!(set.contains(path), "{path} should not be on disk");
    }
    for want in [
        ".prism/scopes/usb-serial.toml",
        "Makefile",
        "MAINTAINERS",
        "drivers/usb/serial/serial00.c",
        "drivers/usb/core/core00.c",
        "include/linux/usb/serial.h",
        "scripts/check.py",
    ] {
        assert!(on_disk.contains(&want.to_string()), "{want} missing");
    }
    assert!(on_disk.len() < all / 10, "{} of {all}", on_disk.len());
    assert!(!info.path.join("fs/ext4").exists());
    // Every file the set says is on disk really is, and nothing else tracked is.
    let tracked: Vec<String> = git(&repo, &["ls-files"])
        .lines()
        .map(str::to_string)
        .collect();
    for p in tracked.iter().filter(|p| set.contains(p)) {
        assert!(info.path.join(p).is_file(), "{p} should be on disk");
    }
    // PRISM's own checks of the folder work, and the sparse index is off in it.
    assert!(gitread::status_entries(&info.path, true)
        .unwrap()
        .is_empty());
    assert_eq!(
        git(&info.path, &["config", "--get", "index.sparse"]).trim(),
        "false"
    );

    // The scope's own check passes once the change is made and the headers are on disk.
    std::fs::write(info.path.join("drivers/usb/serial/DONE"), "ok\n").unwrap();
    let ok = std::process::Command::new("python3")
        .args(["scripts/check.py", "drivers/usb/serial"])
        .current_dir(&info.path)
        .status()
        .unwrap();
    assert!(ok.success());
    gitread::commit_all(&info.path, "feat: done").unwrap();

    // An unscoped ticket's folder is the full folder it always was.
    let full = mgr.prepare("T02").unwrap();
    assert!(!gitread::is_sparse(&full.path));
    assert_eq!(files_on_disk(&full.path).len(), all);

    // The sparse branch merges cleanly into the full main folder.
    git(&repo, &["merge", "--no-edit", &info.branch]);
    assert!(repo.join("drivers/usb/serial/DONE").is_file());
}

#[test]
fn files_and_name_patterns_switch_to_pattern_mode() {
    let tmp = TempDir::new("sparse-pattern");
    let repo = tmp.path().join("repo");
    generate(&repo, 1500);
    let mut s = Scope::new("ext4", vec!["fs/ext4".into()]);
    s.read = vec!["include/linux/usb/serial.h".into()];
    s.build_files = vec!["Kconfig*".into()];
    commit_scope(&repo, &s);
    let set = s.clone().normalized().sparse_set(&repo);
    assert!(!set.is_cone());
    assert_eq!(set.files, ["include/linux/usb/serial.h"]);
    let info = WorktreeManager::with_default_root(&repo)
        .prepare_with("T03", Some(&set))
        .unwrap();
    let on_disk = files_on_disk(&info.path);
    assert!(on_disk.contains(&"fs/jbd2/Kconfig".to_string()));
    assert!(on_disk.contains(&"include/linux/usb/serial.h".to_string()));
    assert!(on_disk.contains(&".prism/scopes/ext4.toml".to_string()));
    assert!(!on_disk.contains(&"include/linux/usb/core.h".to_string()));
    assert!(!on_disk.contains(&"fs/jbd2/jbd2_00.c".to_string()));
    for path in &on_disk {
        assert!(set.contains(path), "{path} should not be on disk");
    }
    assert!(gitread::status_entries(&info.path, true)
        .unwrap()
        .is_empty());
}

#[test]
fn the_windows_preflight_names_case_pairs_and_reserved_names() {
    let tmp = TempDir::new("sparse-win");
    let repo = tmp.path().join("repo");
    generate(&repo, 1500);
    let net = Scope::new("net", vec!["net/netfilter".into(), "drivers/misc".into()]).normalized();
    let problems = scope::windows_problems(&repo, &net.sparse_set(&repo));
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].contains("xt_CONNMARK.h") || problems[0].contains("xt_connmark.h"));
    assert!(problems[1].contains("aux.c"));
    let usb = Scope::new("usb", vec!["drivers/usb/serial".into()]).normalized();
    assert!(scope::windows_problems(&repo, &usb.sparse_set(&repo)).is_empty());
}

#[test]
fn the_generated_fixture_is_what_the_tests_expect() {
    let tmp = TempDir::new("fixture");
    let repo = tmp.path().join("repo");
    let bare = tmp.path().join("bare.git");
    big_repo::generate_with_bare(&repo, &bare, 2500);
    assert_eq!(git(&repo, &["ls-files"]).lines().count(), 2500);
    for dir in [
        "drivers/usb/serial",
        "drivers/usb/core",
        "include/linux/usb",
        "fs/ext4",
        "fs/jbd2",
        "arch",
    ] {
        assert!(repo.join(dir).is_dir(), "{dir}");
    }
    assert_eq!(
        std::fs::read_dir(repo.join("drivers/usb/serial"))
            .unwrap()
            .filter(|e| e
                .as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "c"))
            .count(),
        40
    );
    assert!(std::fs::read_to_string(repo.join("MAINTAINERS"))
        .unwrap()
        .contains("F:\tdrivers/usb/serial/"));
    // The check fails until the change is made and the headers are there.
    let check = |dir: &Path| {
        std::process::Command::new("python3")
            .args(["scripts/check.py", "drivers/usb/serial"])
            .current_dir(dir)
            .output()
            .unwrap()
    };
    assert!(!check(&repo).status.success());
    std::fs::write(repo.join("drivers/usb/serial/DONE"), "ok\n").unwrap();
    assert!(check(&repo).status.success());
    std::fs::remove_file(repo.join("include/linux/usb/serial.h")).unwrap();
    let out = check(&repo);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("serial.h"));
    // Same generator, same tree.
    let again = tmp.path().join("again");
    big_repo::generate(&again, 2500);
    assert_eq!(
        git(&repo, &["rev-parse", "HEAD^{tree}"]),
        git(&again, &["rev-parse", "HEAD^{tree}"])
    );
    // The bare copy serves partial clones; the clone is a promisor repository.
    assert_eq!(
        git(&bare, &["config", "--get", "uploadpack.allowFilter"]).trim(),
        "true"
    );
    let clone = tmp.path().join("clone");
    let url = format!("file://{}", bare.display());
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            "--sparse",
            &url,
            clone.to_str().unwrap(),
        ],
    );
    assert!(gitread::has_promisor_remote(&clone));
    assert!(!gitread::has_promisor_remote(&repo));
}

/// The real size: 36,000 files. A scoped ticket folder is a few percent of it and quick to make.
#[test]
fn the_36000_file_fixture_gives_a_tiny_ticket_folder() {
    let tmp = TempDir::new("sparse-36k");
    let repo = tmp.path().join("repo");
    let started = std::time::Instant::now();
    generate(&repo, 36_000);
    let generated = started.elapsed();
    let mut s = Scope::new("usb-serial", vec!["drivers/usb/serial".into()]);
    s.read = vec!["include/linux/usb".into(), "drivers/usb/core".into()];
    s.build = vec!["scripts".into()];
    commit_scope(&repo, &s);
    let set = s.clone().normalized().sparse_set(&repo);
    let started = std::time::Instant::now();
    let info = WorktreeManager::with_default_root(&repo)
        .prepare_with("T01", Some(&set))
        .unwrap();
    let made = started.elapsed();
    let on_disk = files_on_disk(&info.path).len();
    let started = std::time::Instant::now();
    let status = gitread::status_entries(&info.path, true).unwrap();
    let status_time = started.elapsed();
    eprintln!(
        "36,000-file fixture: generated in {generated:?}; sparse ticket folder in {made:?} with {on_disk} files; status {status_time:?}"
    );
    assert!(status.is_empty());
    assert!(on_disk * 20 < 36_000, "{on_disk} files is not under 5%");
}

// ---- prism scope check --------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn scope_check_passes_with_the_needed_folder_and_fails_clearly_without_it() {
    use prism_core::cli::run_cli;
    let tmp = TempDir::new("sck");
    let repo = tmp.path().join("repo");
    generate(&repo, 1500);
    let mut s = Scope::new("usb-serial", vec!["drivers/usb/serial".into()]);
    s.read = vec!["include/linux/usb".into()];
    s.checks.setup = vec!["test -f Makefile".into()];
    s.checks.ticket = vec!["test -f include/linux/usb/serial.h".into()];
    s.checks.milestone = vec!["test ! -e fs/ext4".into()];
    s.checkout = Some(prism_core::scope::CheckoutMode::Sparse);
    commit_scope(&repo, &s);

    let ok = run_cli(["scope", "check", "usb-serial"], &repo).unwrap();
    assert!(
        ok.contains("temporary sparse folder") && ok.contains("[milestone] passed"),
        "{ok}"
    );
    assert!(
        !repo
            .join(".prism/worktrees/scope-check-usb-serial")
            .exists(),
        "the temporary folder is removed"
    );
    assert!(!git(&repo, &["worktree", "list"]).contains("scope-check"));

    // The needed folder is not part of the scope any more: the check says so and what to do.
    s.read = Vec::new();
    commit_scope(&repo, &s);
    let err = run_cli(["scope", "check", "usb-serial"], &repo)
        .unwrap_err()
        .to_string();
    for needle in ["[ticket] FAILED", "serial.h", "--build", "--full"] {
        assert!(err.contains(needle), "{needle:?} missing from {err}");
    }
    assert!(
        !repo
            .join(".prism/worktrees/scope-check-usb-serial")
            .exists(),
        "removed after a failure too"
    );
}
