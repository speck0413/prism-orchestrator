//! The kernel-shaped fixture repository for the scoped-work tests (`scripts/uat/make_big_repo.py`),
//! generated at a size the test chooses. Needs `python3` (or `python`) and `git`.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "tempdir.rs"]
mod tempdir;
/// A temporary directory that is removed when dropped (also on panic).
pub use tempdir::TempDir;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/uat/make_big_repo.py")
}

fn python() -> &'static str {
    if Command::new("python3").arg("--version").output().is_ok() {
        "python3"
    } else {
        "python"
    }
}

/// Generate the fixture with about `files` files in `dest` (a new folder).
pub fn generate(dest: &Path, files: usize) {
    let status = Command::new(python())
        .arg(script())
        .arg(dest)
        .arg("--files")
        .arg(files.to_string())
        .output()
        .expect("python must be installed to build the fixture");
    assert!(
        status.status.success(),
        "make_big_repo.py failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
}

/// Generate the fixture and also a bare copy that allows partial-clone filters.
pub fn generate_with_bare(dest: &Path, bare: &Path, files: usize) {
    let status = Command::new(python())
        .arg(script())
        .arg(dest)
        .arg("--files")
        .arg(files.to_string())
        .arg("--bare")
        .arg(bare)
        .output()
        .expect("python must be installed to build the fixture");
    assert!(
        status.status.success(),
        "make_big_repo.py failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
}

/// Run `git <args>` in `dir`; panics with its output on failure. Returns stdout.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}
