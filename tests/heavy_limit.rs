//! Heavy commands queue for their own slots, apart from the agent pool: with four tickets
//! working at once and `max_parallel_heavy = 1`, never two heavy commands run together.
//! (Its own test binary: the heavy gate is process-wide.)
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{run_orchestrator, CommandExecutionLog, CommandRunner, RunStatus};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[derive(Default)]
struct Counting {
    live: AtomicUsize,
    peak: AtomicUsize,
    heavy_runs: AtomicUsize,
    cheap_peak: AtomicUsize,
    cheap_live: AtomicUsize,
}

impl CommandRunner for Counting {
    fn run_command(&self, command: &str, _dir: &Path) -> CommandExecutionLog {
        let (live, peak, runs) = if command.contains("e2e") {
            (&self.live, &self.peak, Some(&self.heavy_runs))
        } else {
            (&self.cheap_live, &self.cheap_peak, None)
        };
        let now = live.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(now, Ordering::SeqCst);
        if let Some(runs) = runs {
            runs.fetch_add(1, Ordering::SeqCst);
        }
        std::thread::sleep(Duration::from_millis(25));
        live.fetch_sub(1, Ordering::SeqCst);
        CommandExecutionLog {
            command: command.to_string(),
            exit_code: Some(0),
            success: true,
            stdout: String::new(),
            stderr: String::new(),
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
        }
    }
}

#[test]
fn heavy_commands_wait_for_their_own_slot_while_agents_keep_their_parallelism() {
    let states = E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"npm run test:e2e\", \"lint\"]",
    );
    let repo = init_workspace(
        "heavy-limit",
        &Cfg {
            runner: "max_parallel_heavy = 1\ndedupe_gate_commands = false",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[]), ("C", &[]), ("D", &[])],
        None,
    );
    let counting = Counting::default();
    let done = run_orchestrator(
        &repo,
        &opts(4),
        &FakeHarness::always_advance("opencode"),
        &counting,
    )
    .unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert_eq!(
        counting.heavy_runs.load(Ordering::SeqCst),
        8,
        "four tickets, QA and the gate"
    );
    assert_eq!(counting.peak.load(Ordering::SeqCst), 1);
    let _ = fs::remove_dir_all(&repo);
}
