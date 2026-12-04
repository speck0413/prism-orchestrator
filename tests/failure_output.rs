//! Dependencies after a merge-in, failure output that keeps the end, exit codes in messages and
//! the per-ticket scratch folder. Fake harnesses and commands (plus `sh` for the output test).
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    read_board, run_orchestrator, CommandExecutionLog, CommandRunner, RunStatus, ShellCommandRunner,
};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn patch_dag(repo: &Path, patch: impl FnOnce(&mut serde_json::Value)) {
    let path = repo.join(".prism/tickets-dag.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    patch(&mut value);
    fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    run_git(repo, &["commit", "-q", "-am", "plan"]);
}

fn qa_gate_states() -> String {
    E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"full-gate\"]",
    )
}

#[test]
fn a_merge_that_changes_a_manifest_runs_the_setup_commands_again_before_the_gate() {
    let states = qa_gate_states();
    let repo = init_workspace(
        "stale-deps",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    patch_dag(&repo, |dag| {
        dag["setup_commands"] = serde_json::json!(["install-deps"]);
    });
    let released = Arc::new(AtomicBool::new(false));
    let repo_for_script = repo.clone();
    let released_c = Arc::clone(&released);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let ticket = env_val(inv, "PRISM_TICKET_ID");
            let state = env_val(inv, "PRISM_STATE_ID");
            if ticket == "T01" && state == "implement" {
                // T01 brings a new dependency into the integration branch.
                fs::write(
                    inv.working_dir.join("package.json"),
                    "{\"dependencies\":{}}\n",
                )
                .unwrap();
            }
            if ticket == "T02" && state == "implement" {
                // T02 only finishes once T01 is merged, so T02's merge-in has news.
                let start = std::time::Instant::now();
                while !released_c.load(Ordering::SeqCst) {
                    let merged = run_git(&repo_for_script, &["log", "--format=%s"])
                        .lines()
                        .any(|l| l.starts_with("Merge ") && l.contains("T01"));
                    if merged || start.elapsed() > Duration::from_secs(30) {
                        released_c.store(true, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            advance("ok")
        }),
    );
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "{:?}",
        state.events.last()
    );

    let log = commands.log();
    assert_eq!(
        commands.count("install-deps"),
        3,
        "one per worktree plus T02 again after package.json arrived: {log:?}"
    );
    let last = |cmd: &str| log.iter().rposition(|c| c == cmd).unwrap();
    assert!(last("install-deps") < last("full-gate"), "{log:?}");
    let events: Vec<_> = state
        .events
        .iter()
        .filter(|e| e.event_type == "setup_rerun")
        .collect();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].ticket_id.as_deref(), Some("T02"));
    assert!(events[0].message.contains("package.json"));
    let _ = fs::remove_dir_all(&repo);
}

/// The agent breaks only its own worktree (the integration branch stays healthy), so the failing
/// gate is the ticket's, not the base's.
fn breaks_its_own_worktree() -> FakeHarness {
    FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            std::fs::write(inv.working_dir.join("broken.flag"), "x").unwrap();
            advance("ok")
        }),
    )
}

/// 600 progress lines, then the one line that matters.
const NOISY_FAILURE: &str = "i=0; while [ $i -lt 600 ]; do echo '   Compiling crate'$i' v0.1.0' >&2; i=$((i+1)); done; echo 'error[E0425]: the real problem is here' >&2; exit 1";

#[test]
fn a_failing_command_saves_its_full_output_and_the_prompt_gets_the_path_and_the_last_lines() {
    let log = ShellCommandRunner.run_command(NOISY_FAILURE, Path::new("."));
    assert!(!log.success);
    assert!(
        log.stderr.contains("Compiling crate0 "),
        "the runner keeps everything"
    );

    let states = qa_gate_states().replace(
        "full-gate",
        &format!("test -f broken.flag || exit 0; {NOISY_FAILURE}"),
    );
    let repo = init_workspace(
        "tail",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let state = run_orchestrator(
        &repo,
        &opts(1),
        &breaks_its_own_worktree(),
        &ShellCommandRunner,
    )
    .unwrap();
    let esc = state.tickets["T01"].escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "required_command_failed");
    assert!(
        esc.reason.contains("the real problem is here"),
        "{}",
        esc.reason
    );
    assert!(!esc.reason.contains("Compiling crate0 "), "{}", esc.reason);
    assert!(
        esc.reason.contains("; grep for the lines you need."),
        "{}",
        esc.reason
    );
    let folder = repo.join(".prism/state/logs/T01");
    // The agents' own logs (`<step>-<n>-agent.log`) sit next to it.
    let saved: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().ends_with("-agent.log"))
        .collect();
    assert_eq!(saved.len(), 1, "{saved:?}");
    let saved = fs::read_to_string(saved[0].path()).unwrap();
    assert!(
        saved.contains("Compiling crate0 "),
        "the file keeps the head"
    );
    assert!(saved.contains("the real problem is here"));
    assert!(
        esc.reason.contains(".prism/state/logs/T01/"),
        "{}",
        esc.reason
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn logs_a_tool_writes_itself_are_named_in_the_prompt() {
    let states = qa_gate_states().replace(
        "required_commands = [\"full-gate\"]",
        "required_commands = [{ command = \"test -f broken.flag || exit 0; echo boom > xrun.log; exit 1\", logs = [\"xrun.log\", \"missing/*.log\"] }]",
    );
    let repo = init_workspace(
        "toollogs",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let state = run_orchestrator(
        &repo,
        &opts(1),
        &breaks_its_own_worktree(),
        &ShellCommandRunner,
    )
    .unwrap();
    let esc = state.tickets["T01"].escalation.as_ref().unwrap();
    assert!(
        esc.reason
            .contains("The tool wrote xrun.log; grep for the lines you need."),
        "{}",
        esc.reason
    );
    assert!(!esc.reason.contains("missing/"), "{}", esc.reason);
    let _ = fs::remove_dir_all(&repo);
}

/// A runner whose command produced no exit code (killed by a signal, timed out).
struct NoExitCode;

impl CommandRunner for NoExitCode {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        // Only the ticket's worktree is broken: the integration branch checkout is healthy.
        let broken = dir.join("broken.flag").exists();
        CommandExecutionLog {
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
            command: command.to_string(),
            exit_code: if broken { None } else { Some(0) },
            success: !broken,
            stdout: String::new(),
            stderr: if broken {
                "killed".into()
            } else {
                String::new()
            },
        }
    }
}

#[test]
fn exit_codes_in_messages_are_a_number_or_no_exit_code_never_a_debug_option() {
    let states = qa_gate_states();
    let repo = init_workspace(
        "exit-text",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let state = run_orchestrator(&repo, &opts(1), &breaks_its_own_worktree(), &NoExitCode).unwrap();
    let mut texts: Vec<String> = state.events.iter().map(|e| e.message.clone()).collect();
    texts.push(
        state.tickets["T01"]
            .escalation
            .as_ref()
            .unwrap()
            .reason
            .clone(),
    );
    texts.extend(read_board(&repo).unwrap().into_iter().map(|e| e.body));
    assert!(
        texts.iter().any(|t| t.contains("no exit code")),
        "{texts:#?}"
    );
    for text in &texts {
        assert!(
            !text.contains("Some(") && !text.contains("exit None"),
            "{text}"
        );
    }

    // A real code reads `exit 1`.
    struct ExitOne;
    impl CommandRunner for ExitOne {
        fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
            let broken = dir.join("broken.flag").exists();
            CommandExecutionLog {
                timed_out_after_secs: None,
                log_file: None,
                tool_logs: Vec::new(),
                command: command.to_string(),
                exit_code: Some(i32::from(broken)),
                success: !broken,
                stdout: String::new(),
                stderr: String::new(),
            }
        }
    }
    let commands = ExitOne;
    let repo2 = init_workspace(
        "exit-num",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let state = run_orchestrator(&repo2, &opts(1), &breaks_its_own_worktree(), &commands).unwrap();
    let reason = &state.tickets["T01"].escalation.as_ref().unwrap().reason;
    assert!(reason.contains("(exit 1)"), "{reason}");
    assert!(!reason.contains("Some(1)"), "{reason}");
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&repo2);
}

#[test]
fn every_dispatch_gets_a_scratch_folder_outside_the_worktree_and_the_prompt_says_to_use_it() {
    let repo = init_workspace(
        "scratch",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    type Dispatch = (String, String, std::path::PathBuf, bool);
    let seen: Arc<Mutex<Vec<Dispatch>>> = Arc::default();
    let seen_c = Arc::clone(&seen);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            seen_c.lock().unwrap().push((
                env_val(inv, "PRISM_SCRATCH"),
                inv.prompt.clone(),
                inv.working_dir.clone(),
                Path::new(&env_val(inv, "PRISM_SCRATCH")).is_dir(),
            ));
            advance("ok")
        }),
    );
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    for (scratch, prompt, worktree, existed) in seen.iter() {
        let scratch = Path::new(scratch);
        assert!(scratch.ends_with(".prism/state/scratch/T01"), "{scratch:?}");
        assert!(existed, "created for the agent");
        assert!(!scratch.starts_with(worktree), "outside the worktree");
        assert!(prompt.contains(&scratch.display().to_string()), "{prompt}");
        assert!(prompt.contains("never `/tmp`"), "{prompt}");
    }
    // Never tracked: the state folder is ignored.
    // (The folder itself is deleted when the ticket is verified.)
    assert!(!repo.join(".prism/state/scratch/T01").exists());
    fs::create_dir_all(repo.join(".prism/state/scratch/T01")).unwrap();
    fs::write(repo.join(".prism/state/scratch/T01/build.log"), "log").unwrap();
    assert!(
        !run_git(&repo, &["status", "--porcelain"]).contains("scratch"),
        "the scratch folder is ignored"
    );
    let _ = fs::remove_dir_all(&repo);
}
