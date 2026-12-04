//! The desktop git report and the status query read the repository in-process: polling them any
//! number of times starts no child process. This binary has no other test, so the counter is exact.

use prism_core::gitread;
use prism_core::process_util::spawned_process_count;
use prism_desktop_lib::collect_git_diff_report;

#[test]
fn polling_the_git_report_and_status_spawns_no_process() {
    let dir = tempdir::registered(format!("prism-desktop-nospawn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    gitread::init_repo(&dir).unwrap();
    gitread::ensure_identity(&dir).unwrap();
    gitread::commit_all(&dir, "initial").unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() { println!(\"x\"); }\n").unwrap();
    std::fs::write(dir.join("new.txt"), "new\n").unwrap();

    let before = spawned_process_count();
    for _ in 0..25 {
        let report = collect_git_diff_report(&dir).expect("report");
        assert_eq!(report.status_entries.len(), 2);
        assert_eq!(report.diff_files.len(), 1);
        assert_eq!(gitread::status_entries(&dir, false).unwrap().len(), 2);
    }
    assert_eq!(
        spawned_process_count(),
        before,
        "the git report and status must not start child processes"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[path = "../../tests/support/tempdir.rs"]
mod tempdir;
