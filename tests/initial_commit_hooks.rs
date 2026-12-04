//! The first commit of a new project is made in-process, except where commit hooks exist: then the
//! `git` command line makes it so the hooks run.

#![cfg(unix)]

use prism_core::{gitread, plan_gen::commit_initial_workspace};
use std::os::unix::fs::PermissionsExt;

fn repo(name: &str) -> std::path::PathBuf {
    let dir = tempdir::registered(format!("prism-hookcommit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    gitread::init_repo(&dir).unwrap();
    gitread::ensure_identity(&dir).unwrap();
    dir
}

#[test]
fn a_commit_hook_runs_when_present_and_the_commit_is_still_made() {
    let dir = repo("with");
    assert!(!gitread::has_commit_hooks(&dir));
    let hook = dir.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\ntouch hook-ran\nexit 0\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(gitread::has_commit_hooks(&dir));
    commit_initial_workspace(&dir, "chore: initial").unwrap();
    assert!(dir.join("hook-ran").exists(), "the hook must have run");
    assert_eq!(
        gitread::log_subjects(&dir, 3).unwrap(),
        vec!["chore: initial"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_hooks_the_commit_is_made_in_process() {
    let dir = repo("without");
    commit_initial_workspace(&dir, "chore: initial").unwrap();
    assert_eq!(
        gitread::log_subjects(&dir, 3).unwrap(),
        vec!["chore: initial"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[path = "support/tempdir.rs"]
mod tempdir;
