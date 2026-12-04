//! Cloning a repository, against a local bare repository (no network). Local paths are allowed
//! by passing the test flag explicitly; the process-wide setting stays off.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only

use prism_core::clone::{
    clone_repo_with, gh_status_with, list_github_repos_with, validate_repo_url_with, CancelFlag,
    CloneErrorKind, CloneProgress,
};
use prism_core::process_util::{command, spawned_process_count};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The tests read a process-wide spawn counter, so they run one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-clone-{tag}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn git(dir: &Path, args: &[&str]) {
    let out = command("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A bare repository with one pushed commit; returns its path.
fn bare_repo(root: &Path) -> PathBuf {
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "hello\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "first"]);
    let bare = root.join("origin.git");
    git(
        root,
        &[
            "clone",
            "-q",
            "--bare",
            work.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    bare
}

#[test]
fn clones_a_local_repository_and_reports_progress() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = temp_dir("ok");
    let bare = bare_repo(&root);
    let dest = root.join("parent").join("copy");
    let mut events: Vec<CloneProgress> = Vec::new();
    let got = clone_repo_with(
        bare.to_str().unwrap(),
        &dest,
        true,
        &mut |p| events.push(p),
        &CancelFlag::new(),
    )
    .unwrap();
    assert_eq!(got, dest);
    assert_eq!(
        std::fs::read_to_string(dest.join("README.md")).unwrap(),
        "hello\n"
    );
    assert!(dest.join(".git").exists());
    assert_eq!(events.first().unwrap().phase, "Starting");
    let last = events.last().unwrap();
    assert_eq!((last.phase.as_str(), last.percent), ("Done", Some(100)));
}

#[test]
fn a_destination_with_files_is_refused_and_left_alone() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = temp_dir("full");
    let bare = bare_repo(&root);
    let dest = root.join("busy");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("mine.txt"), "keep").unwrap();
    let before = spawned_process_count();
    let err = clone_repo_with(
        bare.to_str().unwrap(),
        &dest,
        true,
        &mut |_| {},
        &CancelFlag::new(),
    )
    .unwrap_err();
    assert_eq!(err.kind, CloneErrorKind::DestinationNotEmpty);
    assert_eq!(spawned_process_count(), before, "git must not start");
    assert_eq!(
        std::fs::read_to_string(dest.join("mine.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn an_empty_existing_destination_is_used() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = temp_dir("empty");
    let bare = bare_repo(&root);
    let dest = root.join("blank");
    std::fs::create_dir_all(&dest).unwrap();
    clone_repo_with(
        bare.to_str().unwrap(),
        &dest,
        true,
        &mut |_| {},
        &CancelFlag::new(),
    )
    .unwrap();
    assert!(dest.join("README.md").exists());
}

#[test]
fn cancelling_stops_git_and_removes_what_this_call_created() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = temp_dir("cancel");
    let bare = bare_repo(&root);
    let dest = root.join("made-here");
    let cancel = CancelFlag::new();
    let c = cancel.clone();
    let err = clone_repo_with(
        bare.to_str().unwrap(),
        &dest,
        true,
        &mut |p| {
            if p.phase == "Starting" {
                c.cancel();
            }
        },
        &cancel,
    )
    .unwrap_err();
    assert_eq!(err.kind, CloneErrorKind::Cancelled);
    assert!(!dest.exists(), "the partial copy is removed");

    // A folder that was already there stays, emptied.
    let pre = root.join("pre-existing");
    std::fs::create_dir_all(&pre).unwrap();
    let cancel = CancelFlag::new();
    let c = cancel.clone();
    let err = clone_repo_with(
        bare.to_str().unwrap(),
        &pre,
        true,
        &mut |_| c.cancel(),
        &cancel,
    )
    .unwrap_err();
    assert_eq!(err.kind, CloneErrorKind::Cancelled);
    assert!(pre.is_dir());
    assert_eq!(std::fs::read_dir(&pre).unwrap().count(), 0);
}

#[test]
fn a_missing_repository_is_reported_as_not_found() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = temp_dir("missing");
    let dest = root.join("copy");
    let err = clone_repo_with(
        root.join("nope.git").to_str().unwrap(),
        &dest,
        true,
        &mut |_| {},
        &CancelFlag::new(),
    )
    .unwrap_err();
    assert_eq!(err.kind, CloneErrorKind::NotFound, "{err}");
    assert!(!dest.exists());
}

#[test]
fn a_refused_address_never_starts_git() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = temp_dir("bad");
    let before = spawned_process_count();
    for bad in [
        "-uhttp://x.y/o/r",
        "ext::sh -c touch /tmp/pwned",
        "https://x.y/o/r\nmore",
    ] {
        for allow in [false, true] {
            let err = clone_repo_with(bad, &root.join("d"), allow, &mut |_| {}, &CancelFlag::new())
                .unwrap_err();
            assert_eq!(err.kind, CloneErrorKind::InvalidUrl);
        }
    }
    // Local paths are refused when the flag is off.
    let err = clone_repo_with(
        "/tmp/some/repo.git",
        &root.join("d"),
        false,
        &mut |_| {},
        &CancelFlag::new(),
    )
    .unwrap_err();
    assert_eq!(err.kind, CloneErrorKind::InvalidUrl);
    assert_eq!(spawned_process_count(), before);
    assert!(!root.join("d").exists());
    assert!(validate_repo_url_with("-x", true).is_err());
}

#[cfg(unix)]
#[test]
fn gh_listing_reads_json_and_status_reads_only_the_exit_code() {
    use std::os::unix::fs::PermissionsExt;
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = temp_dir("gh");
    let fake = root.join("gh");
    std::fs::write(
        &fake,
        r#"#!/bin/sh
if [ "$1" = "auth" ]; then echo "Logged in to github.com account someone (keyring)"; exit 0; fi
cat <<'JSON'
[{"name":"folio","nameWithOwner":"me/folio","description":"A PDF app","isPrivate":true,"updatedAt":"2026-01-02T00:00:00Z","url":"https://github.com/me/folio"},
 {"name":"notes","nameWithOwner":"me/notes","description":null,"isPrivate":false,"updatedAt":"2026-01-01T00:00:00Z","url":"https://github.com/me/notes"},
 {"name":"odd","nameWithOwner":"me/odd","description":"","isPrivate":false,"updatedAt":"x","url":"git://evil/odd"}]
JSON
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let p = fake.to_str().unwrap();
    let st = gh_status_with(p);
    assert!(st.installed && st.signed_in);
    let all = list_github_repos_with(p, None).unwrap();
    assert_eq!(all.len(), 2, "the entry with a refused address is dropped");
    assert!(all[0].is_private);
    let some = list_github_repos_with(p, Some("PDF")).unwrap();
    assert_eq!(some.len(), 1);
    assert_eq!(some[0].name_with_owner, "me/folio");
    let none = gh_status_with(root.join("no-such-gh").to_str().unwrap());
    assert!(!none.installed && !none.signed_in);
}

#[path = "support/tempdir.rs"]
mod tempdir;

/// "Copy only what is needed": the history and the file list come now, the files only for what is
/// asked for; history is never cut.
#[cfg(unix)]
#[test]
fn a_partial_copy_has_the_history_and_no_files_until_asked() {
    use prism_core::clone::{clone_repo_options, CloneOptions};
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = temp_dir("partial");
    let bare = bare_repo(&root);
    git(&bare, &["config", "uploadpack.allowFilter", "true"]);
    git(&bare, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let dest = root.join("copy");
    let url = format!("file://{}", bare.display());
    clone_repo_options(
        &url,
        &dest,
        true,
        CloneOptions { partial: true },
        &mut |_| {},
        &CancelFlag::new(),
    )
    .unwrap();
    let cfg = std::fs::read_to_string(dest.join(".git/config")).unwrap();
    assert!(cfg.contains("partialclonefilter = blob:none"), "{cfg}");
    let log = command("git")
        .args(["log", "--oneline"])
        .current_dir(&dest)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&log.stdout).contains("first"));
    // The list of files is there although no blob was fetched.
    let tree = command("git")
        .args(["ls-tree", "-r", "--name-only", "HEAD"])
        .current_dir(&dest)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&tree.stdout).contains("README.md"));
}
