#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only
use prism_core::{
    skill_file_path, AgentSignal, CliHarnessAdapter, HarnessAdapter, HarnessError,
    HarnessInvocation, HarnessKind, StateMachine, TicketDag, WorktreeManager,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-s2-{prefix}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn prism_bin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_prism"))
}

fn prism_bin() -> Command {
    Command::new(prism_bin_path())
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn init_temp_git_repo(prefix: &str) -> PathBuf {
    let dir = temp_dir(prefix);
    run_git(&dir, &["init"]);
    run_git(&dir, &["config", "user.name", "PRISM Test"]);
    run_git(&dir, &["config", "user.email", "prism-test@example.com"]);
    fs::write(dir.join("README.md"), "# Temp Repo\n").expect("write readme");
    run_git(&dir, &["add", "README.md"]);
    run_git(&dir, &["commit", "-m", "initial commit"]);
    dir
}

#[cfg(unix)]
fn write_executable_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write mock harness script");
    let mut perms = fs::metadata(path).expect("script metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("chmod +x mock script");
}

#[test]
fn temp_repo_worktree_cli_lifecycle_prepare_isolate_and_clean() {
    let repo = init_temp_git_repo("wt-lifecycle");

    // 1. Prepare worktree for T02_slice
    let out = prism_bin()
        .args(["worktree", "prepare", "T02_slice"])
        .current_dir(&repo)
        .output()
        .expect("run prism worktree prepare");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "expected prepare success, stderr: {stderr}"
    );

    let expected_branch = TicketDag::worktree_branch_for("T02_slice");
    let expected_path = repo.join(".prism/worktrees/t02-slice");
    assert!(
        stdout.contains(&expected_branch),
        "stdout should contain branch {expected_branch}: {stdout}"
    );
    assert!(expected_path.is_dir(), "worktree directory should exist");

    // Verify worktree is on the deterministic branch
    let wt_branch = run_git(&expected_path, &["rev-parse", "--abbrev-ref", "HEAD"]);
    assert_eq!(wt_branch, expected_branch);

    // Verify file isolation between worktree and main repo
    fs::write(expected_path.join("isolated.txt"), "slice work\n").expect("write isolated file");
    assert!(
        !repo.join("isolated.txt").exists(),
        "file written in worktree must not leak into main repo"
    );

    // 2. Duplicate prepare fails cleanly
    let dup = prism_bin()
        .args(["worktree", "prepare", "T02_slice"])
        .current_dir(&repo)
        .output()
        .expect("run duplicate prepare");
    assert!(!dup.status.success(), "duplicate prepare should fail");
    assert!(
        String::from_utf8_lossy(&dup.stderr).contains("already exists"),
        "stderr: {}",
        String::from_utf8_lossy(&dup.stderr)
    );

    // 3. Parallel second worktree T03
    let out2 = prism_bin()
        .args(["worktree", "prepare", "T03"])
        .current_dir(&repo)
        .output()
        .expect("run second prepare");
    assert!(
        out2.status.success(),
        "second worktree prepare failed: {}",
        String::from_utf8_lossy(&out2.stderr)
    );
    assert!(repo.join(".prism/worktrees/t03").is_dir());

    // 4. Clean both worktrees and verify directories and branches are removed
    for ticket in ["T02_slice", "T03"] {
        let clean = prism_bin()
            .args(["worktree", "clean", ticket])
            .current_dir(&repo)
            .output()
            .expect("run prism worktree clean");
        let clean_stderr = String::from_utf8_lossy(&clean.stderr);
        assert!(
            clean.status.success(),
            "clean {ticket} failed: {clean_stderr}"
        );

        let branch = TicketDag::worktree_branch_for(ticket);
        let verify = Command::new("git")
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ])
            .current_dir(&repo)
            .output()
            .expect("verify branch deleted");
        assert!(
            !verify.status.success(),
            "branch {branch} should be deleted after clean"
        );
    }
    assert!(!expected_path.exists(), "t02-slice dir should be removed");
    assert!(
        !repo.join(".prism/worktrees/t03").exists(),
        "t03 dir should be removed"
    );

    // 5. Cleaning an already-cleaned ticket fails cleanly
    let again = prism_bin()
        .args(["worktree", "clean", "T02_slice"])
        .current_dir(&repo)
        .output()
        .expect("run clean again");
    assert!(!again.status.success(), "second clean should fail");
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("no worktree or branch found"),
        "stderr: {}",
        String::from_utf8_lossy(&again.stderr)
    );

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn worktree_cli_rejects_invalid_ticket_id() {
    let repo = init_temp_git_repo("wt-invalid-id");

    let out = prism_bin()
        .args(["worktree", "prepare", "../escape"])
        .current_dir(&repo)
        .output()
        .expect("run worktree prepare with invalid id");

    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("invalid ticket id"),
        "expected invalid ticket id error, got: {stderr}"
    );

    let _ = fs::remove_dir_all(&repo);
}

#[cfg(unix)]
#[test]
fn mock_harness_invokes_cli_generates_skill_captures_streams_and_parses_signal() {
    let repo = init_temp_git_repo("mock-harness-e2e");
    let mgr = WorktreeManager::with_default_root(&repo);
    let wt = mgr.prepare("T05").expect("prepare worktree T05");

    let script_path = repo.join("mock-harness.sh");
    write_executable_script(
        &script_path,
        r#"#!/usr/bin/env sh
set -eu
echo "mock-harness: received args: $*" >&2
if [ ! -x "$PRISM_BIN" ]; then
  echo "PRISM_BIN is not executable: $PRISM_BIN" >&2
  exit 2
fi
if [ ! -f "$PRISM_SKILL_FILE" ]; then
  echo "PRISM_SKILL_FILE missing: $PRISM_SKILL_FILE" >&2
  exit 3
fi
echo "mock-harness: skill verified at $PRISM_SKILL_FILE"
echo '{"signal": "advance", "summary": "Mock harness completed slice T05"}'
"#,
    );

    let adapter =
        CliHarnessAdapter::new(HarnessKind::OpenCode, Some(script_path), prism_bin_path());

    let invocation = HarnessInvocation {
        working_dir: wt.path.clone(),
        prompt: "Implement slice T05".into(),
        model: Some("claude-haiku".into()),
        skill_file: None, // Should be auto-generated as a drop-in skill
        env: vec![],
        resume_session: None,
    };

    let output = adapter.invoke(&invocation).expect("invoke mock harness");
    assert_eq!(output.exit_code, Some(0));
    assert!(
        output
            .stderr
            .contains("mock-harness: received args: run --model claude-haiku Implement slice T05"),
        "captured stderr: {}",
        output.stderr
    );
    assert!(
        output.stdout.contains("skill verified"),
        "captured stdout: {}",
        output.stdout
    );
    assert_eq!(
        output.signal,
        AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            same_failure_as_last: false,
            target_state: None,
            summary: "Mock harness completed slice T05".into(),
            notes: None,
        }
    );

    // Verify automatic drop-in skill file was generated inside the worktree
    let generated_skill = skill_file_path(&wt.path);
    assert!(generated_skill.is_file(), "drop-in SKILL.md should exist");
    let skill_text = fs::read_to_string(&generated_skill).expect("read generated skill");
    assert!(
        skill_text.contains(&prism_bin_path().display().to_string()),
        "skill should expose resolved prism binary path"
    );
    assert!(skill_text.contains("dag validate <file>"));
    assert!(
        !skill_text.contains("worktree prepare") && !skill_text.contains("\" run"),
        "skill must not advertise orchestration commands to agents"
    );

    // Verify strict handoff: parsed AgentSignal drives deterministic StateMachine transition
    let mut sm = StateMachine::default_implementation();
    assert_eq!(sm.current_state().id, "make_it_red");
    let next = sm
        .apply_signal(output.signal)
        .expect("apply advance signal");
    assert_eq!(next.id, "make_it_green");

    mgr.clean("T05").expect("clean worktree T05");
    let _ = fs::remove_dir_all(&repo);
}

#[cfg(unix)]
#[test]
fn mock_harness_enforces_strict_ownership_no_semantic_judgment_and_reports_nonzero_exit() {
    let dir = temp_dir("mock-harness-strict");

    // 1. Prose-only stdout must fail with MissingSignal (never inferred as Advance)
    let prose_script = dir.join("prose-only.sh");
    write_executable_script(
        &prose_script,
        r#"#!/usr/bin/env sh
echo "All unit and integration tests passed! We are ready to advance."
"#,
    );
    let adapter = CliHarnessAdapter::new(HarnessKind::Claude, Some(prose_script), prism_bin_path());
    let inv = HarnessInvocation {
        working_dir: dir.clone(),
        prompt: "Test strict ownership".into(),
        model: None,
        skill_file: None,
        env: vec![],
        resume_session: None,
    };
    let err = adapter.invoke(&inv).unwrap_err();
    assert!(
        matches!(err, HarnessError::MissingSignal { .. }),
        "expected MissingSignal for prose-only output, got: {err:?}"
    );

    // 2. Non-zero exit code must fail with NonZeroExit carrying captured stderr
    let failing_script = dir.join("failing.sh");
    write_executable_script(
        &failing_script,
        r#"#!/usr/bin/env sh
echo "fatal: harness crashed" >&2
exit 42
"#,
    );
    let failing_adapter =
        CliHarnessAdapter::new(HarnessKind::Codex, Some(failing_script), prism_bin_path());
    let err = failing_adapter.invoke(&inv).unwrap_err();
    match err {
        HarnessError::NonZeroExit {
            exit_code, stderr, ..
        } => {
            assert_eq!(exit_code, Some(42));
            assert!(
                stderr.contains("fatal: harness crashed"),
                "stderr: {stderr}"
            );
        }
        other => panic!("expected NonZeroExit, got: {other:?}"),
    }

    let _ = fs::remove_dir_all(&dir);
}

#[path = "support/tempdir.rs"]
mod tempdir;
