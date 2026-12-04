//! Process-wide child registry and shutdown flag (item A1).
//!
//! Kept in its own test binary with a single test: `terminate_all_children` and the global
//! shutdown flag affect every child of the process, so they must not share a process with
//! unrelated tests that spawn children.
#![cfg(unix)]

use prism_core::process_util::{
    clear_shutdown_request, live_child_count, pid_is_alive, run_command_isolated,
};
use prism_core::{request_shutdown, shutdown_requested, terminate_all_children};
use std::process::Command;
use std::time::{Duration, Instant};

fn wait_until(what: &str, timeout: Duration, mut cond: impl FnMut() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn spawn_sleeper(pid_file: std::path::PathBuf) -> std::thread::JoinHandle<(bool, bool, Duration)> {
    std::thread::spawn(move || {
        let start = Instant::now();
        let mut cmd = Command::new("sh");
        // The grandchild `sleep` must die too: it shares the child's process group.
        cmd.arg("-c").arg(format!(
            "sleep 60 & echo $! > '{}'; wait",
            pid_file.display()
        ));
        let out = run_command_isolated(&mut cmd, Some(Duration::from_secs(120)), None)
            .expect("spawn sleeper");
        (out.success(), out.interrupted, start.elapsed())
    })
}

fn read_pid(path: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[test]
fn registry_terminates_children_and_shutdown_flag_stops_wait_loops() {
    let dir = tempdir::registered(format!("prism-shutdown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // 1. terminate_all_children() kills every registered process group.
    assert_eq!(live_child_count(), 0);
    let pid_a = dir.join("a.pid");
    let pid_b = dir.join("b.pid");
    let a = spawn_sleeper(pid_a.clone());
    let b = spawn_sleeper(pid_b.clone());
    wait_until("both children registered", Duration::from_secs(10), || {
        live_child_count() == 2 && read_pid(&pid_a).is_some() && read_pid(&pid_b).is_some()
    });
    let grandchild_a = read_pid(&pid_a).unwrap();
    let grandchild_b = read_pid(&pid_b).unwrap();
    assert!(pid_is_alive(grandchild_a) && pid_is_alive(grandchild_b));

    assert_eq!(terminate_all_children(), 2);
    let (ok_a, _, elapsed_a) = a.join().unwrap();
    let (ok_b, _, elapsed_b) = b.join().unwrap();
    assert!(
        !ok_a && !ok_b,
        "terminated children must not report success"
    );
    assert!(
        elapsed_a < Duration::from_secs(10) && elapsed_b < Duration::from_secs(10),
        "wait loops must return promptly after termination ({elapsed_a:?}, {elapsed_b:?})"
    );
    wait_until("grandchildren to die", Duration::from_secs(5), || {
        !pid_is_alive(grandchild_a) && !pid_is_alive(grandchild_b)
    });
    assert_eq!(live_child_count(), 0, "reaped children are unregistered");

    // 2. The global shutdown flag makes a running wait loop kill its group and return promptly.
    let pid_c = dir.join("c.pid");
    let c = spawn_sleeper(pid_c.clone());
    wait_until("third child running", Duration::from_secs(10), || {
        read_pid(&pid_c).is_some()
    });
    let grandchild_c = read_pid(&pid_c).unwrap();
    assert!(!shutdown_requested());
    request_shutdown();
    assert!(shutdown_requested());
    let (ok_c, interrupted_c, elapsed_c) = c.join().unwrap();
    assert!(!ok_c);
    assert!(
        interrupted_c,
        "output must be flagged as interrupted by shutdown"
    );
    assert!(elapsed_c < Duration::from_secs(10), "took {elapsed_c:?}");
    wait_until("third grandchild to die", Duration::from_secs(5), || {
        !pid_is_alive(grandchild_c)
    });

    // 3. While shutting down, no new child is spawned.
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "echo should-not-run"]);
    let err = run_command_isolated(&mut cmd, None, None).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);

    clear_shutdown_request();
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "echo back"]);
    let out = run_command_isolated(&mut cmd, None, None).unwrap();
    assert_eq!(out.stdout.trim(), "back");

    let _ = std::fs::remove_dir_all(&dir);
}

#[path = "support/tempdir.rs"]
mod tempdir;
