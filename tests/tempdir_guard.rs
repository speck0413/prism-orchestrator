//! The shared temp-dir guard (`tests/support/tempdir.rs`) removes its directory on drop and when a
//! test panics, and the process-exit registry removes the plain-path helpers' directories.

#[path = "support/tempdir.rs"]
mod tempdir;

use std::path::PathBuf;

#[test]
fn guard_removes_its_directory_on_drop() {
    let guard = tempdir::TempDir::new("tmpguard-drop");
    let path = guard.path().to_path_buf();
    std::fs::write(path.join("f"), "x").unwrap();
    assert!(path.is_dir());
    drop(guard);
    assert!(!path.exists());
}

#[test]
fn guard_removes_its_directory_when_the_test_panics() {
    let seen = std::sync::Mutex::new(PathBuf::new());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let guard = tempdir::TempDir::new("tmpguard-panic");
        *seen.lock().unwrap() = guard.path().to_path_buf();
        panic!("boom");
    }));
    assert!(result.is_err());
    assert!(!seen.lock().unwrap().exists());
}

/// The exit-time registry really removes: a child copy of this test binary makes directories with
/// `make`/`registered`, exits normally, and the parent checks they are gone.
#[cfg(unix)]
#[test]
fn registered_directories_are_removed_when_the_process_exits() {
    if let Ok(report) = std::env::var("PRISM_TMPGUARD_CHILD") {
        let a = tempdir::make("tmpguard-exit");
        let b = tempdir::registered(format!("prism-tmpguard-reg-{}", std::process::id()));
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("f"), "x").unwrap();
        std::fs::write(report, format!("{}\n{}\n", a.display(), b.display())).unwrap();
        return;
    }
    let holder = tempdir::TempDir::new("tmpguard-report");
    let report = holder.path().join("paths.txt");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "registered_directories_are_removed_when_the_process_exits",
            "--exact",
            "--test-threads=1",
        ])
        .env("PRISM_TMPGUARD_CHILD", &report)
        .status()
        .unwrap();
    assert!(status.success());
    let text = std::fs::read_to_string(&report).unwrap();
    let paths: Vec<&str> = text.lines().collect();
    assert_eq!(paths.len(), 2);
    for p in paths {
        assert!(!std::path::Path::new(p).exists(), "{p} survived the exit");
    }
}
