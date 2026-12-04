//! The path to a human for environment problems and decisions. Fakes only (as in
//! `base_broken.rs`): a gate fails in a test the ticket does not own, on the integration branch
//! too (T049), or fails with a host error that does not reproduce on a clean checkout (T070r), or
//! an agent asks for a decision. The planner gets at most one pass that may only add setup
//! commands or hand over to a person; the person gets one card; tickets with the same cause join
//! it; the rest of the run carries on.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    read_board, resolve_ticket_escalation, run_orchestrator, AgentSignal, CommandExecutionLog,
    CommandRunner, RunState, RunStatus, TicketDag, TicketStatus,
};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What the gate prints when it fails.
#[derive(Clone, Copy)]
enum Failure {
    /// A test the ticket does not own fails: the OCR runtime is not provisioned.
    UnownedTest,
    /// The machine runs out of file watches (only in the ticket's worktree).
    Emfile,
    /// The headless browser's GPU process crashes (only in the ticket's worktree).
    Gpu,
    /// The disk is full (only in the ticket's worktree): only the owner can fix it.
    Enospc,
    /// EMFILE on the first run in a worktree only: a transient fault under load.
    EmfileOnce,
}

/// `gate` fails in a worktree that holds `needs-ocr` unless `fixed` is set (or `FIXED` exists);
/// on the clean base it fails (UnownedTest) or passes (Emfile).
struct Gate {
    kind: Failure,
    fixed: Arc<AtomicBool>,
    runs: Mutex<Vec<(String, bool)>>,
    failed_once: AtomicBool,
}

impl Gate {
    fn new(kind: Failure) -> Self {
        Self {
            kind,
            fixed: Arc::new(AtomicBool::new(false)),
            runs: Mutex::new(Vec::new()),
            failed_once: AtomicBool::new(false),
        }
    }
}

impl CommandRunner for Gate {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        let base = is_base_check(dir);
        self.runs.lock().unwrap().push((command.to_string(), base));
        if command == "bash scripts/provision.sh" {
            // The planner's setup command: it does not cure this machine.
            return CommandExecutionLog {
                command: command.to_string(),
                exit_code: Some(0),
                success: true,
                stdout: String::new(),
                stderr: String::new(),
                timed_out_after_secs: None,
                log_file: None,
                tool_logs: Vec::new(),
            };
        }
        let healthy = self.fixed.load(Ordering::SeqCst) || dir.join("FIXED").exists();
        let ok = match (command, self.kind, base) {
            ("gate", _, _) if healthy => true,
            ("gate", Failure::UnownedTest, _) => !dir.join("needs-ocr").exists() && !base,
            ("gate", Failure::Emfile | Failure::Gpu | Failure::Enospc, true) => true,
            ("gate", Failure::Emfile | Failure::Gpu | Failure::Enospc, false) => {
                !dir.join("needs-ocr").exists()
            }
            ("gate", Failure::EmfileOnce, true) => true,
            ("gate", Failure::EmfileOnce, false) => self.failed_once.swap(true, Ordering::SeqCst),
            _ => true,
        };
        let stderr = match self.kind {
            Failure::UnownedTest => {
                "test ocr_paddle::blank_image_returns_zero_words ... FAILED\n  --> src-tauri/tests/ocr_paddle.rs\nlibonnxruntime.so is missing (run scripts/fetch-ocr-runtime.sh)"
            }
            Failure::Gpu => {
                "[1190569:1190651:1130/225254.1:ERROR:gpu_process_host.cc:1044] GPU process exited unexpectedly: exit_code=5\nbrowser.newPage: Target page, context or browser has been closed"
            }
            Failure::Enospc => "write failed: ENOSPC: no space left on device, write",
            Failure::Emfile | Failure::EmfileOnce => {
                "Unhandled Rejection Error: EMFILE: too many open files, watch '/work/vite.config.ts'"
            }
        };
        CommandExecutionLog {
            command: command.to_string(),
            exit_code: Some(i32::from(!ok)),
            success: ok,
            stdout: String::new(),
            stderr: if ok {
                String::new()
            } else {
                stderr.to_string()
            },
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
        }
    }
}

fn qa_gate(command: &str) -> String {
    E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        &format!("label = \"QA\"\nrequired_commands = [\"{command}\"]"),
    )
}

fn fenced(plan: serde_json::Value) -> String {
    format!(
        "Looking at it.\n```json\n{}\n```\n",
        serde_json::to_string_pretty(&plan).unwrap()
    )
}

struct Run {
    done: RunState,
    repo: std::path::PathBuf,
    planner_passes: usize,
    planner_prompts: Vec<String>,
}

/// Run `tickets` (the ones in `needy` write `needs-ocr` into their worktree, so the gate fails
/// for them only) with a planner that answers with `plan`.
fn run_case(
    tag: &str,
    kind: Failure,
    tickets: &[(&str, &[&str])],
    needy: &[&str],
    plan: Option<serde_json::Value>,
    parallel: usize,
    runner: &str,
) -> Run {
    let states = qa_gate("gate");
    let runner_text = format!("max_human_wait_secs = 0\n{runner}");
    let repo = init_workspace(
        tag,
        &Cfg {
            runner: &runner_text,
            states: &states,
            ..Cfg::default()
        },
        "implement",
        tickets,
        Some("m1"),
    );
    fs::create_dir_all(repo.join("scripts")).unwrap();
    fs::write(repo.join("scripts/provision.sh"), "#!/bin/sh\ntrue\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "provisioning script"]);
    let passes = Arc::new(AtomicUsize::new(0));
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (passes_c, prompts_c) = (Arc::clone(&passes), Arc::clone(&prompts));
    let needy: Vec<String> = needy.iter().map(|s| s.to_string()).collect();
    let mut harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                passes_c.fetch_add(1, Ordering::SeqCst);
                prompts_c.lock().unwrap().push(inv.prompt.clone());
            } else if env_val(inv, "PRISM_TICKET_ID").starts_with("FIX") {
                fs::write(inv.working_dir.join("FIXED"), "yes").unwrap();
            } else if needy.contains(&env_val(inv, "PRISM_TICKET_ID")) {
                fs::write(inv.working_dir.join("needs-ocr"), "x").unwrap();
            }
            advance("ok")
        }),
    );
    if let Some(plan) = plan {
        harness = harness.with_stdout_prefix(Box::new(move |inv| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                fenced(plan.clone())
            } else {
                String::new()
            }
        }));
    }
    let gate = Gate::new(kind);
    let done = run_orchestrator(&repo, &opts(parallel), &harness, &gate).unwrap();
    let planner_passes = passes.load(Ordering::SeqCst);
    let planner_prompts = prompts.lock().unwrap().clone();
    Run {
        done,
        repo,
        planner_passes,
        planner_prompts,
    }
}

fn cards(repo: &Path) -> Vec<prism_core::BoardEntry> {
    read_board(repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("human_request"))
        .collect()
}

/// A plan that tries to make the ticket skip the test it does not own.
fn test_edit_plan() -> serde_json::Value {
    serde_json::json!({
        "rationale": "make the gate green",
        "actions": [{"action": "add_tickets", "milestone_id": "m1", "tickets": [{
            "title": "Skip the OCR tests",
            "description": "Edit src-tauri/tests/ocr_paddle.rs so the real-engine tests skip without the runtime",
            "acceptance_criteria": ["the OCR tests skip when the runtime is missing"],
            "owned_paths": ["src-tauri/tests/", "FIXED"], "layers_impacted": ["Core", "CLI"]
        }]}]
    })
}

#[test]
fn a_gate_that_fails_in_a_test_nobody_owns_and_on_the_clean_base_goes_to_one_planner_pass_then_one_card(
) {
    // T049: the OCR tests fail on the integration branch itself. A and B both hit it; C does not.
    let run = run_case(
        "hr-t049",
        Failure::UnownedTest,
        &[("A", &[]), ("B", &[]), ("C", &[])],
        &["A", "B"],
        Some(test_edit_plan()),
        1,
        "max_replans_per_subject = 3",
    );
    let done = &run.done;
    // Classified by Rust, not by an agent: nobody was asked, nobody signalled anything but advance.
    assert_eq!(run.planner_passes, 1, "at most one planner pass");
    assert_eq!(done.replan_attempts["base:gate"], 1);
    let prompt = &run.planner_prompts[0];
    assert!(prompt.contains("ONE pass"), "{prompt}");
    assert!(
        !prompt.contains("`amend`: rewrite"),
        "ticket-editing actions are not offered: {prompt}"
    );
    // The planner's test-edit plan was rejected, and nothing it asked for exists.
    let board = read_board(&run.repo).unwrap();
    assert!(
        board
            .iter()
            .any(|e| e.body.contains("Plan rejected") && e.body.contains("workaround")),
        "{:#?}",
        board.iter().map(|e| &e.body).collect::<Vec<_>>()
    );
    let dag = TicketDag::load_from_file(run.repo.join(".prism/tickets-dag.json")).unwrap();
    assert_eq!(dag.tickets.len(), 3, "no ticket was added");
    // A and B wait for a person, on one request; C carried on and merged meanwhile.
    for id in ["A", "B"] {
        assert_eq!(done.tickets[id].status, TicketStatus::AwaitingHuman, "{id}");
        assert_eq!(
            done.tickets[id].awaiting_request.as_deref(),
            Some("base:gate"),
            "{id}"
        );
        assert!(done.tickets[id].waiting_for_base.is_none(), "{id}");
        assert_eq!(done.tickets[id].merge_gate_failures, 0, "{id}");
    }
    assert_eq!(done.tickets["C"].status, TicketStatus::Verified);
    assert_eq!(done.human_requests.len(), 1);
    assert_eq!(done.human_requests["base:gate"].tickets, vec!["A", "B"]);
    assert!(done.needs_human.contains_key("base:gate"));
    assert_ne!(done.status, RunStatus::Completed);
    // The one card: what is wrong, the evidence, the clean-base reproduction, what was tried,
    // options with a recommendation, and the exact action.
    let cards = cards(&run.repo);
    assert_eq!(cards.len(), 1, "one card, however many tickets");
    let card = &cards[0].body;
    for needle in [
        "Needs you — environment",
        "Failing command: `gate`",
        "libonnxruntime.so is missing",
        "On a clean checkout of the integration branch",
        "Already tried:",
        "1. ",
        "(recommended)",
        "prism ticket resolve A --note",
        "Affected tickets: A",
    ] {
        assert!(card.contains(needle), "card lacks {needle:?}:\n{card}");
    }
    assert!(
        card.contains("planner's one pass produced no valid environment fix"),
        "{card}"
    );
    // The inbox entry the GUI banner and `prism status` read.
    assert!(done.needs_human.contains_key("base:gate"));
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn a_second_ticket_with_the_same_cause_joins_the_open_request_without_a_second_card() {
    // One at a time: A raises the request; B runs afterwards, hits the same cause and joins.
    let run = run_case(
        "hr-join",
        Failure::UnownedTest,
        &[("A", &[]), ("B", &[])],
        &["A", "B"],
        None,
        1,
        "max_replans_per_subject = 3",
    );
    let done = &run.done;
    assert_eq!(done.human_requests.len(), 1);
    let mut tickets = done.human_requests["base:gate"].tickets.clone();
    tickets.sort();
    assert_eq!(tickets, vec!["A", "B"]);
    assert_eq!(cards(&run.repo).len(), 1);
    assert!(
        read_board(&run.repo)
            .unwrap()
            .iter()
            .any(|e| e.subject == "B"
                && e.meta_str("outcome") == Some("human_request_joined")
                && e.body.contains("same cause")),
        "B joined the request instead of getting a card"
    );
    assert_eq!(run.planner_passes, 1, "one pass for the one cause");
    for id in ["A", "B"] {
        assert_eq!(done.tickets[id].status, TicketStatus::AwaitingHuman, "{id}");
    }
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn answering_the_request_through_one_ticket_releases_every_ticket_with_that_cause() {
    let run = run_case(
        "hr-resolve",
        Failure::UnownedTest,
        &[("A", &[]), ("B", &[])],
        &["A", "B"],
        None,
        2,
        "max_replans_per_subject = 3",
    );
    assert_eq!(run.done.human_requests.len(), 1);
    resolve_ticket_escalation(
        &run.repo,
        "A",
        "Option 1: I provisioned the OCR runtime on this machine.",
        None,
        None,
    )
    .unwrap();
    let state = prism_core::load_run_state(&run.repo).unwrap().unwrap();
    assert!(state.human_requests.is_empty());
    assert!(!state.needs_human.contains_key("base:gate"));
    assert!(state.base_broken.is_empty());
    for id in ["A", "B"] {
        assert_eq!(state.tickets[id].status, TicketStatus::Queued, "{id}");
        assert!(state.tickets[id].awaiting_request.is_none(), "{id}");
        assert!(
            state.tickets[id]
                .pending_resolution_note
                .as_deref()
                .is_some_and(|n| n.contains("provisioned the OCR runtime")),
            "{id}"
        );
    }
    let board = read_board(&run.repo).unwrap();
    assert!(board
        .iter()
        .any(|e| e.subject == "base:gate" && e.body.contains("Human answered")));
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn a_host_error_that_does_not_reproduce_is_retried_once_then_gets_one_planner_pass_then_a_person() {
    // T070r: vitest dies with EMFILE in the ticket's worktree and passes on a clean checkout.
    let run = run_case(
        "hr-emfile",
        Failure::Emfile,
        &[("A", &[]), ("B", &[])],
        &["A", "B"],
        Some(test_edit_plan()),
        1,
        "max_replans_per_subject = 3",
    );
    let done = &run.done;
    assert_eq!(run.planner_passes, 1, "retried once, then one planner pass");
    assert!(read_board(&run.repo)
        .unwrap()
        .iter()
        .any(|e| e.meta_str("outcome") == Some("host_fault_retry")));
    assert!(done.base_broken["gate"].signature.as_deref() == Some("emfile"));
    assert!(!done.base_broken["gate"].reproduced);
    assert_eq!(done.human_requests.len(), 1);
    for id in ["A", "B"] {
        assert_eq!(done.tickets[id].status, TicketStatus::AwaitingHuman, "{id}");
        assert_eq!(done.tickets[id].merge_gate_failures, 0, "{id}");
    }
    let cards = cards(&run.repo);
    assert_eq!(cards.len(), 1);
    let card = &cards[0].body;
    assert!(card.contains("EMFILE"), "{card}");
    assert!(card.contains("passed on the clean checkout"), "{card}");
    assert!(card.contains("(recommended)"), "{card}");
    assert!(card.contains("prism ticket resolve"), "{card}");
    let dag = TicketDag::load_from_file(run.repo.join(".prism/tickets-dag.json")).unwrap();
    assert_eq!(dag.tickets.len(), 2, "no test-edit ticket was created");
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn setup_commands_the_planner_adds_are_the_one_allowed_fix_and_a_recurrence_goes_to_a_person() {
    // The planner adds a (valid) setup command; the gate still fails on the base afterwards.
    let plan = serde_json::json!({
        "rationale": "the runtime is fetched by a committed script",
        "actions": [{"action": "setup_commands_add", "commands": ["bash scripts/provision.sh"]}]
    });
    let run = run_case(
        "hr-setup-recurs",
        Failure::UnownedTest,
        &[("A", &[])],
        &["A"],
        Some(plan),
        1,
        "max_replans_per_subject = 3",
    );
    assert_eq!(run.planner_passes, 1, "never a second pass");
    let done = &run.done;
    assert_eq!(done.tickets["A"].status, TicketStatus::AwaitingHuman);
    let cards = cards(&run.repo);
    assert_eq!(cards.len(), 1);
    assert!(
        cards[0]
            .body
            .contains("The planner added the setup command(s) bash scripts/provision.sh"),
        "{}",
        cards[0].body
    );
    let dag = TicketDag::load_from_file(run.repo.join(".prism/tickets-dag.json")).unwrap();
    assert!(dag
        .setup_commands
        .contains(&"bash scripts/provision.sh".to_string()));
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn a_setup_command_that_changes_the_machine_is_refused() {
    let plan = serde_json::json!({
        "rationale": "install it",
        "actions": [{"action": "setup_commands_add", "commands": ["sudo apt-get install tesseract-ocr"]}]
    });
    let run = run_case(
        "hr-setup-sudo",
        Failure::UnownedTest,
        &[("A", &[])],
        &["A"],
        Some(plan),
        1,
        "max_replans_per_subject = 3",
    );
    assert_eq!(run.planner_passes, 1);
    let dag = TicketDag::load_from_file(run.repo.join(".prism/tickets-dag.json")).unwrap();
    assert!(dag.setup_commands.is_empty());
    assert_eq!(run.done.tickets["A"].status, TicketStatus::AwaitingHuman);
    let _ = fs::remove_dir_all(&run.repo);
}

/// A ticket whose implementer asks for a decision (T: which library?).
fn decision_run(tag: &str, plan: Option<serde_json::Value>, runner: &str) -> Run {
    let repo = init_workspace(
        tag,
        &Cfg {
            runner: &format!("max_human_wait_secs = 0\nauto_decide = \"ask\"\n{runner}"),
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[])],
        Some("m1"),
    );
    fs::create_dir_all(repo.join("scripts")).unwrap();
    fs::write(repo.join("scripts/provision.sh"), "#!/bin/sh\ntrue\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "provisioning script"]);
    let passes = Arc::new(AtomicUsize::new(0));
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (passes_c, prompts_c) = (Arc::clone(&passes), Arc::clone(&prompts));
    let mut harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                passes_c.fetch_add(1, Ordering::SeqCst);
                prompts_c.lock().unwrap().push(inv.prompt.clone());
                return advance("planned");
            }
            if env_val(inv, "PRISM_TICKET_ID") == "A" {
                return Ok(AgentSignal::Blocked {
                    reason: "Which PDF library renders pages?\n1. lopdf (pure Rust, no rendering)\n2. pdfium-render (recommended, needs the pdfium binary)\n3. mupdf (AGPL)".into(),
                    notes: None,
                    kind: Some("decision".into()),
                });
            }
            advance("ok")
        }),
    );
    if let Some(plan) = plan {
        harness = harness.with_stdout_prefix(Box::new(move |inv| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                fenced(plan.clone())
            } else {
                String::new()
            }
        }));
    }
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let planner_prompts = prompts.lock().unwrap().clone();
    Run {
        done,
        repo,
        planner_passes: passes.load(Ordering::SeqCst),
        planner_prompts,
    }
}

#[test]
fn a_decision_blocker_gets_one_planner_pass_that_cannot_decide_then_a_person_with_options() {
    let plan = serde_json::json!({
        "rationale": "use the lighter library",
        "actions": [{"action": "resume", "ticket_id": "A", "note": "Use lopdf and skip rendering tests"}]
    });
    let run = decision_run("hr-decision", Some(plan), "max_replans_per_subject = 3");
    let done = &run.done;
    assert_eq!(run.planner_passes, 1, "one pass, then a person");
    assert!(run.planner_prompts[0].contains("ONE pass"));
    assert_eq!(done.tickets["A"].status, TicketStatus::AwaitingHuman);
    assert_eq!(
        done.tickets["A"].awaiting_request.as_deref(),
        Some("decision:A")
    );
    // B carried on while A waited.
    assert_eq!(done.tickets["B"].status, TicketStatus::Verified);
    let cards = cards(&run.repo);
    assert_eq!(cards.len(), 1);
    let card = &cards[0].body;
    for needle in [
        "Needs you — decision",
        "Which PDF library renders pages?",
        "1. lopdf",
        "2. pdfium-render (recommended, needs the pdfium binary) (recommended)",
        "3. mupdf",
        "prism ticket resolve A --note",
    ] {
        assert!(card.contains(needle), "card lacks {needle:?}:\n{card}");
    }
    // The person's answer reaches the implementer and the ticket continues.
    resolve_ticket_escalation(&run.repo, "A", "Option 2: pdfium-render.", None, None).unwrap();
    let state = prism_core::load_run_state(&run.repo).unwrap().unwrap();
    assert_eq!(state.tickets["A"].status, TicketStatus::Queued);
    assert!(state.human_requests.is_empty());
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn a_planner_that_hands_a_decision_over_supplies_the_options_of_the_card() {
    let plan = serde_json::json!({
        "rationale": "only a person can choose a licence",
        "actions": [{"action": "escalate_human", "reason": "The choice changes the licence of the product",
            "options": [
                {"label": "pdfium-render", "detail": "BSD, needs the pdfium binary"},
                {"label": "mupdf", "detail": "AGPL"}
            ], "recommended": 1}]
    });
    let run = decision_run(
        "hr-decision-planner",
        Some(plan),
        "max_replans_per_subject = 3",
    );
    assert_eq!(run.planner_passes, 1);
    let cards = cards(&run.repo);
    assert_eq!(cards.len(), 1);
    let card = &cards[0].body;
    assert!(
        card.contains("1. pdfium-render — BSD, needs the pdfium binary (recommended)"),
        "{card}"
    );
    assert!(card.contains("2. mupdf — AGPL"), "{card}");
    assert!(
        card.contains("The planner's conclusion: The choice changes the licence"),
        "{card}"
    );
    let _ = fs::remove_dir_all(&run.repo);
}

/// T112's shape: the ticket first escalated for scope (the planner resumed it, one intervention
/// spent), then asks for a decision. The decision still gets its own planner pass, and the card
/// carries what the planner supplied. The first escalation also says "on this machine", which
/// must not turn an explicit escalate_to_planning into an environment blocker (T118).
#[test]
fn a_decision_after_an_earlier_planner_intervention_still_gets_its_pass_and_a_card_with_options() {
    let repo = init_workspace(
        "hr-decision-after-scope",
        &Cfg {
            runner: "max_human_wait_secs = 0\nauto_decide = \"ask\"\nmax_replans_per_subject = 3",
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        Some("m1"),
    );
    let a_calls = Arc::new(AtomicUsize::new(0));
    let planner_calls = Arc::new(AtomicUsize::new(0));
    let (a_c, p_c) = (Arc::clone(&a_calls), Arc::clone(&planner_calls));
    let p_c2 = Arc::clone(&planner_calls);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                p_c.fetch_add(1, Ordering::SeqCst);
                return advance("planned");
            }
            if a_c.fetch_add(1, Ordering::SeqCst) == 0 {
                return Ok(AgentSignal::EscalateToPlanning {
                    target_planning_state: "spec_prd".into(),
                    reason: "scope: the fix needs lib.rs registration, which is not testable on this machine alone".into(),
                    notes: None,
                });
            }
            Ok(AgentSignal::Blocked {
                reason: "Which library renders the pages?".into(),
                notes: None,
                kind: Some("decision".into()),
            })
        }),
    )
    .with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        let plan = if p_c2.load(Ordering::SeqCst) <= 1 {
            serde_json::json!({"rationale": "widen it", "actions": [
                {"action": "resume", "ticket_id": "A", "note": "You may touch lib.rs"}]})
        } else {
            serde_json::json!({"rationale": "a person must choose", "actions": [
                {"action": "escalate_human", "reason": "licence choice",
                 "options": [{"label": "pdfium-render", "detail": "BSD"}, {"label": "mupdf", "detail": "AGPL"}],
                 "recommended": 2}]})
        };
        fenced(plan)
    }));
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        planner_calls.load(Ordering::SeqCst),
        2,
        "the scope escalation and the decision each got a planner pass"
    );
    assert_eq!(done.tickets["A"].status, TicketStatus::AwaitingHuman);
    let cards = cards(&repo);
    assert_eq!(cards.len(), 1, "{cards:#?}");
    let card = &cards[0].body;
    assert!(card.contains("Needs you — decision"), "{card}");
    assert!(card.contains("1. pdfium-render — BSD"), "{card}");
    assert!(card.contains("2. mupdf — AGPL (recommended)"), "{card}");
    assert!(!card.contains("used all"), "{card}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_decision_card_without_any_options_says_so_instead_of_inventing_a_recommendation() {
    let run = decision_run_blocked_text(
        "hr-decision-no-options",
        "Which approach should the export take?",
    );
    let cards = cards(&run);
    assert_eq!(cards.len(), 1);
    let card = &cards[0].body;
    assert!(card.contains("No options were given"), "{card}");
    assert!(!card.contains("(recommended)"), "{card}");
    let _ = fs::remove_dir_all(&run);
}

/// The planner is off; ticket A asks a decision with `text` and no numbered options.
fn decision_run_blocked_text(tag: &str, text: &'static str) -> std::path::PathBuf {
    let repo = init_workspace(
        tag,
        &Cfg {
            runner: "max_human_wait_secs = 0\nmax_replans_per_subject = 0",
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        Some("m1"),
    );
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |_, _| {
            Ok(AgentSignal::Blocked {
                reason: text.into(),
                notes: None,
                kind: Some("decision".into()),
            })
        }),
    );
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    repo
}

#[test]
fn with_the_planner_switched_off_a_decision_goes_to_a_person_without_a_pass() {
    let run = decision_run("hr-decision-off", None, "max_replans_per_subject = 0");
    assert_eq!(run.planner_passes, 0);
    assert_eq!(run.done.tickets["A"].status, TicketStatus::AwaitingHuman);
    assert_eq!(cards(&run.repo).len(), 1);
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn environment_blockers_declared_by_agents_with_the_same_host_fault_share_one_request() {
    let repo = init_workspace(
        "hr-agent-env",
        &Cfg {
            runner: "max_human_wait_secs = 0",
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[])],
        Some("m1"),
    );
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            Ok(AgentSignal::Blocked {
                reason: format!(
                    "vitest fails for {} with EMFILE: too many open files, watch; same on a clean checkout of master. Failing command: `npx vitest run`.",
                    env_val(inv, "PRISM_TICKET_ID")
                ),
                notes: None,
                kind: Some("environment".into()),
            })
        }),
    );
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.human_requests.len(), 1);
    assert!(done.human_requests.contains_key("env:emfile"));
    for id in ["A", "B"] {
        assert_eq!(done.tickets[id].status, TicketStatus::AwaitingHuman, "{id}");
        assert_eq!(
            done.tickets[id].awaiting_request.as_deref(),
            Some("env:emfile")
        );
    }
    assert_eq!(cards(&repo).len(), 1);
    // No planner pass: an environment blocker goes straight to a person.
    assert!(!harness.dispatches().iter().any(|c| c.state == "planner"));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_decision_that_comes_back_after_the_planners_one_setup_fix_goes_to_a_person_at_once() {
    let plan = serde_json::json!({
        "rationale": "the pdfium binary is fetched by a committed script",
        "actions": [{"action": "setup_commands_add", "commands": ["bash scripts/provision.sh"]}]
    });
    let run = decision_run(
        "hr-decision-recurs",
        Some(plan),
        "max_replans_per_subject = 3",
    );
    // A was resumed once with the setup commands, asked again, and no second pass was spent.
    assert_eq!(run.planner_passes, 1);
    let a = &run.done.tickets["A"];
    assert_eq!(a.status, TicketStatus::AwaitingHuman);
    assert_eq!(a.awaiting_request.as_deref(), Some("decision:A"));
    let dag = TicketDag::load_from_file(run.repo.join(".prism/tickets-dag.json")).unwrap();
    assert!(dag
        .setup_commands
        .contains(&"bash scripts/provision.sh".to_string()));
    assert_eq!(cards(&run.repo).len(), 1);
    let _ = fs::remove_dir_all(&run.repo);
}

fn config_fix_plan() -> serde_json::Value {
    serde_json::json!({
        "rationale": "software rendering in the browser test config",
        "actions": [{"action": "add_tickets", "milestone_id": "m1", "tickets": [{
            "id": "FIX1", "title": "Run the component tests with software rendering",
            "description": "Add --disable-gpu and --use-gl=swiftshader to the browser launch options and limit workers",
            "acceptance_criteria": ["the component tests no longer crash the GPU process"],
            "owned_paths": ["vitest.config.ts", "FIXED"], "layers_impacted": ["Core", "CLI"]
        }]}]
    })
}

#[test]
fn a_gpu_crash_gets_one_planner_pass_that_adds_a_config_fix_and_the_parked_ticket_is_released() {
    let run = run_case(
        "hr-gpu",
        Failure::Gpu,
        &[("A", &[])],
        &["A"],
        Some(config_fix_plan()),
        1,
        "max_replans_per_subject = 3",
    );
    assert_eq!(run.planner_passes, 1);
    assert!(run.planner_prompts[0].contains("--disable-gpu"));
    assert_eq!(run.done.status, RunStatus::Completed);
    assert!(run.done.human_requests.is_empty());
    assert_eq!(run.done.tickets["A"].status, TicketStatus::Verified);
    assert_eq!(run.done.tickets["FIX1"].status, TicketStatus::Verified);
    assert!(cards(&run.repo).is_empty());
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn a_full_disk_goes_to_a_person_with_no_planner_pass_and_no_retry() {
    let run = run_case(
        "hr-enospc",
        Failure::Enospc,
        &[("A", &[])],
        &["A"],
        Some(config_fix_plan()),
        1,
        "max_replans_per_subject = 3",
    );
    assert_eq!(run.planner_passes, 0);
    assert_eq!(run.done.tickets["A"].status, TicketStatus::AwaitingHuman);
    let cards = cards(&run.repo);
    assert_eq!(cards.len(), 1);
    assert!(cards[0].body.contains("enospc") || cards[0].body.contains("ENOSPC"));
    assert!(!read_board(&run.repo)
        .unwrap()
        .iter()
        .any(|e| e.meta_str("outcome") == Some("host_fault_retry")));
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn a_transient_emfile_that_passes_on_the_retry_costs_no_planner_pass_and_no_card() {
    let run = run_case(
        "hr-transient",
        Failure::EmfileOnce,
        &[("A", &[])],
        &["A"],
        Some(config_fix_plan()),
        1,
        "max_replans_per_subject = 3",
    );
    assert_eq!(run.planner_passes, 0);
    assert_eq!(run.done.status, RunStatus::Completed);
    assert!(run.done.human_requests.is_empty());
    assert!(run.done.base_broken.is_empty());
    assert!(cards(&run.repo).is_empty());
    let _ = fs::remove_dir_all(&run.repo);
}

fn wait_until(repo: &Path, what: &str, mut cond: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !cond() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(60),
            "timed out waiting for {what}: {:#?}",
            prism_core::load_run_state(repo).ok().flatten().map(|s| (
                s.tickets
                    .iter()
                    .map(|(id, t)| (id.clone(), t.status))
                    .collect::<Vec<_>>(),
                s.events
                    .iter()
                    .map(|e| e.message.clone())
                    .collect::<Vec<_>>()
            ))
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A live run (it waits up to a minute for a person) where A and B each raise `signal` until a
/// person answers; the person answers through `resolve_ticket_escalation` (what `prism ticket
/// resolve` and the GUI's Resolve button call) while the run is still running.
fn live_answer_case(
    tag: &str,
    runner: &str,
    stuck: &[&str],
    parked: TicketStatus,
    requests: usize,
    plan: Option<serde_json::Value>,
    signal: fn(&str) -> AgentSignal,
) {
    let repo = init_workspace(
        tag,
        &Cfg {
            runner: &format!("max_human_wait_secs = 60\n{runner}"),
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[])],
        Some("m1"),
    );
    let answered = Arc::new(AtomicBool::new(false));
    let answered_c = Arc::clone(&answered);
    let stuck_owned: Vec<String> = stuck.iter().map(|s| s.to_string()).collect();
    let mut harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                return advance("planned");
            }
            let id = env_val(inv, "PRISM_TICKET_ID");
            if answered_c.load(Ordering::SeqCst) || !stuck_owned.contains(&id) {
                return advance("ok");
            }
            Ok(signal(&id))
        }),
    );
    if let Some(plan) = plan {
        harness = harness.with_stdout_prefix(Box::new(move |inv| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                fenced(plan.clone())
            } else {
                String::new()
            }
        }));
    }
    let commands = FakeCommands::all_pass();
    let done = std::thread::scope(|scope| {
        let run = scope.spawn(|| run_orchestrator(&repo, &opts(1), &harness, &commands));
        wait_until(&repo, "the tickets wait for a person", || {
            prism_core::load_run_state(&repo)
                .ok()
                .flatten()
                .is_some_and(|s| {
                    // Parked, and the card is out (the planner's pass is over).
                    stuck
                        .iter()
                        .all(|id| s.tickets.get(*id).is_some_and(|t| t.status == parked))
                        && s.human_requests.len() == requests
                        && (requests > 0 || !s.needs_human.is_empty())
                })
        });
        let waiting = prism_core::load_run_state(&repo).unwrap().unwrap();
        assert_eq!(waiting.human_requests.len(), requests);
        assert!(!run.is_finished(), "the run is still alive");
        answered.store(true, Ordering::SeqCst);
        resolve_ticket_escalation(&repo, "A", "Option 1: I fixed it.", None, None).unwrap();
        run.join().unwrap().expect("run finishes")
    });
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    for id in ["A", "B"] {
        assert_eq!(done.tickets[id].status, TicketStatus::Verified, "{id}");
    }
    assert!(done.human_requests.is_empty());
    assert!(
        !done
            .events
            .iter()
            .any(|e| e.message.contains("Ignored escalation resolution")),
        "{:#?}",
        done.events
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_live_run_takes_the_answer_to_an_environment_request_and_releases_both_tickets() {
    live_answer_case(
        "hr-live-env",
        "",
        &["A", "B"],
        TicketStatus::AwaitingHuman,
        1,
        None,
        |who| {
            AgentSignal::Blocked {
        reason: format!(
            "vitest fails for {who} with EMFILE: too many open files, watch; same on a clean checkout of master. Failing command: `npx vitest run`."
        ),
        notes: None,
        kind: Some("environment".into()),
    }
        },
    );
}

#[test]
fn a_live_run_takes_the_answer_to_an_escalation_routed_to_a_person_and_releases_the_ticket() {
    live_answer_case(
        "hr-live-escalate",
        "max_replans_per_subject = 3",
        &["A"],
        TicketStatus::Blocked,
        0,
        Some(serde_json::json!({
            "rationale": "only a person can settle the contradiction",
            "actions": [{"action": "escalate_human", "reason": "The spec contradicts itself", "options": []}]
        })),
        |_| AgentSignal::EscalateToPlanning {
            target_planning_state: "spec_prd".into(),
            reason: "The spec contradicts itself about export formats.".into(),
            notes: None,
        },
    );
}

#[test]
fn a_live_run_takes_the_answer_to_a_decision_the_planner_handed_to_a_person() {
    live_answer_case(
        "hr-live-decision",
        "max_replans_per_subject = 3",
        &["A"],
        TicketStatus::AwaitingHuman,
        1,
        Some(serde_json::json!({
            "rationale": "only a person can choose a licence",
            "actions": [{"action": "escalate_human", "reason": "The choice changes the licence",
                "options": [{"label": "pdfium-render", "detail": "BSD"}, {"label": "mupdf", "detail": "AGPL"}]}]
        })),
        |_| AgentSignal::Blocked {
            reason: "Which PDF library renders pages?\n1. pdfium-render\n2. mupdf".into(),
            notes: None,
            kind: Some("decision".into()),
        },
    );
}

// ---- decisions with a recommended option are applied by PRISM ----------------------------------

/// Ticket A asks for a decision once (planner off or a planner that hands it over); B carries on.
fn auto_run(tag: &str, plan: Option<serde_json::Value>, runner: &str, text: &'static str) -> Run {
    let repo = init_workspace(
        tag,
        &Cfg {
            runner: &format!("max_human_wait_secs = 0\n{runner}"),
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[])],
        Some("m1"),
    );
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(
        repo.join("docs/PRD.md"),
        "# Spec\n\nA PDF tool.\n\n## Decisions and edge cases\n- Question: old\n  - Choice: x\n  - user_decided: true\n\n## Other\nkept\n",
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "spec"]);
    let asked = Arc::new(AtomicBool::new(false));
    let passes = Arc::new(AtomicUsize::new(0));
    let passes_c = Arc::clone(&passes);
    let mut harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                passes_c.fetch_add(1, Ordering::SeqCst);
                return advance("planned");
            }
            if env_val(inv, "PRISM_TICKET_ID") == "A" && !asked.swap(true, Ordering::SeqCst) {
                return Ok(AgentSignal::Blocked {
                    reason: text.into(),
                    notes: None,
                    kind: Some("decision".into()),
                });
            }
            advance("ok")
        }),
    );
    if let Some(plan) = plan {
        harness = harness.with_stdout_prefix(Box::new(move |inv| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                fenced(plan.clone())
            } else {
                String::new()
            }
        }));
    }
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    Run {
        done,
        repo,
        planner_passes: passes.load(Ordering::SeqCst),
        planner_prompts: Vec::new(),
    }
}

const WITH_RECOMMENDATION: &str = "Which PDF library renders pages?\n1. lopdf (pure Rust, no rendering)\n2. pdfium-render (recommended, needs the pdfium binary)\n3. mupdf (AGPL)";
const WITHOUT_RECOMMENDATION: &str =
    "Which PDF library renders pages?\n1. lopdf (pure Rust)\n2. pdfium-render\n3. mupdf (AGPL)";

fn planner_hands_over(recommended: Option<usize>) -> serde_json::Value {
    let mut action = serde_json::json!({"action": "escalate_human",
        "reason": "Which PDF library renders pages?",
        "options": [{"label": "lopdf", "detail": "pure Rust"}, {"label": "pdfium-render", "detail": "needs the binary"}]});
    if let Some(n) = recommended {
        action["recommended"] = n.into();
    }
    serde_json::json!({"rationale": "a choice", "actions": [action]})
}

fn human_cards(repo: &Path) -> usize {
    cards(repo).len()
}

#[test]
fn a_recommended_decision_is_applied_recorded_announced_and_the_ticket_resumes() {
    let run = auto_run(
        "hr-auto-agent",
        None,
        "max_replans_per_subject = 0",
        WITH_RECOMMENDATION,
    );
    assert_eq!(human_cards(&run.repo), 0, "{:#?}", cards(&run.repo));
    assert_eq!(run.done.tickets["A"].status, TicketStatus::Verified);
    assert!(run.done.human_requests.is_empty());
    let notice = read_board(&run.repo)
        .unwrap()
        .into_iter()
        .find(|e| e.meta_str("outcome") == Some("decision_auto"))
        .expect("a notice in Agent Chat");
    for needle in [
        "Decided automatically:",
        "pdfium-render",
        "prism decision override D1 <option|text>",
    ] {
        assert!(notice.body.contains(needle), "{}", notice.body);
    }
    let spec = fs::read_to_string(run.repo.join("docs/PRD.md")).unwrap();
    assert!(spec.contains("decided_by: prism (recommended)"), "{spec}");
    assert!(spec.contains("Choice: pdfium-render"), "{spec}");
    assert!(spec.contains("## Other\nkept"), "{spec}");
    let record = fs::read_to_string(run.repo.join(".prism/spec-record.json")).unwrap();
    assert!(record.contains("prism (recommended)"), "{record}");
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn a_planner_recommendation_is_applied_too_but_a_missing_one_goes_to_a_person() {
    let run = auto_run(
        "hr-auto-planner",
        Some(planner_hands_over(Some(2))),
        "max_replans_per_subject = 3",
        WITHOUT_RECOMMENDATION,
    );
    assert_eq!(run.planner_passes, 1);
    assert_eq!(human_cards(&run.repo), 0);
    assert_eq!(run.done.tickets["A"].status, TicketStatus::Verified);
    assert_eq!(
        run.done.auto_decisions[0].choice,
        "pdfium-render (needs the binary)"
    );
    let _ = fs::remove_dir_all(&run.repo);

    // No `recommended` from the planner and none in the text: a person decides.
    let run = auto_run(
        "hr-auto-none",
        Some(planner_hands_over(None)),
        "max_replans_per_subject = 3",
        WITHOUT_RECOMMENDATION,
    );
    assert_eq!(human_cards(&run.repo), 1);
    assert_eq!(run.done.tickets["A"].status, TicketStatus::AwaitingHuman);
    assert!(run.done.auto_decisions.is_empty());
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn auto_decide_ask_sends_even_a_recommended_decision_to_a_person() {
    let run = auto_run(
        "hr-auto-ask",
        None,
        "max_replans_per_subject = 0\nauto_decide = \"ask\"",
        WITH_RECOMMENDATION,
    );
    assert_eq!(human_cards(&run.repo), 1);
    assert_eq!(run.done.tickets["A"].status, TicketStatus::AwaitingHuman);
    assert!(run.done.auto_decisions.is_empty());
    let _ = fs::remove_dir_all(&run.repo);
}

#[test]
fn overriding_an_automatic_decision_records_the_choice_and_adds_a_follow_up_ticket() {
    let run = auto_run(
        "hr-auto-override",
        None,
        "max_replans_per_subject = 0",
        WITH_RECOMMENDATION,
    );
    assert_eq!(run.done.tickets["A"].status, TicketStatus::Verified);
    let (applied, message) = prism_core::override_decision(&run.repo, "D1", "3").unwrap();
    assert!(applied, "{message}");
    assert!(message.contains("follow-up ticket"), "{message}");
    let dag = TicketDag::load_from_file(run.repo.join(".prism/tickets-dag.json")).unwrap();
    let follow = dag
        .tickets
        .iter()
        .find(|t| t.title.starts_with("Change behaviour"))
        .expect("a follow-up ticket");
    assert_eq!(follow.depends_on, vec!["A".to_string()]);
    assert!(
        follow.description.contains("mupdf"),
        "{}",
        follow.description
    );
    let state = prism_core::load_run_state(&run.repo).unwrap().unwrap();
    assert!(state.auto_decisions[0].overridden);
    assert_eq!(state.auto_decisions[0].follow_up, vec![follow.id.clone()]);
    let spec = fs::read_to_string(run.repo.join("docs/PRD.md")).unwrap();
    assert!(spec.contains("decided_by: person (override)"), "{spec}");
    assert!(spec.contains("Choice: mupdf (AGPL)"), "{spec}");
    // An unknown id and the same choice again are refused.
    assert!(prism_core::override_decision(&run.repo, "D9", "1").is_err());
    assert!(prism_core::override_decision(&run.repo, "D1", "3").is_err());
    let _ = fs::remove_dir_all(&run.repo);
}
