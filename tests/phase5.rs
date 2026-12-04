//! Phase 5, part A: every prompt comes from markdown on disk. Fake harnesses only.

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::prompts::{self, TEMPLATES};
use prism_core::{
    append_board_entry, generate_plan_with, read_board, run_orchestrator, AgentSignal, BoardEntry,
    BoardKind, HarnessAdapter, HarnessCommandSpec, HarnessError, HarnessInvocation, HarnessOutput,
    PlanOptions, PlanRequest, PrismConfig, RunStatus,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// Replace every template and role file with a unique sentinel that still passes every value
/// through, so whatever else shows up in a prompt was put there by Rust.
fn sentinelize(repo: &Path) {
    for def in TEMPLATES {
        let path = repo.join(def.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let content = if def.group == "docs" || def.path.ends_with("deviation-markers.md") {
            // Data, not words of a prompt: the phrases PRISM matches.
            continue;
        } else if def.group == "agents" {
            format!("[[AGENT:{}]]\n", def.path)
        } else if def.group == "phrases" {
            prompts::parse_labels(def.default)
                .keys()
                .map(|key| format!("{key}: [[P:{def_path}:{key}]]\n", def_path = def.path))
                .collect()
        } else if def.path.ends_with("board-labels.md") {
            prompts::parse_labels(def.default)
                .keys()
                .map(|key| format!("{key}: [[L:{key}]]\n"))
                .collect()
        } else {
            let mut text = format!("[[S:{}]]", def.path);
            for name in prompts::placeholders(def.default) {
                if name == "item" || name == "index" {
                    continue;
                }
                match name.strip_prefix("> ") {
                    Some(include) => text.push_str(&format!(" ; {{{{> {include}}}}}")),
                    None => text.push_str(&format!(" ; {{{{{name}}}}}")),
                }
            }
            text.push('\n');
            text
        };
        fs::write(path, content).unwrap();
    }
}

/// Plain-word data the fixtures supply; it may appear in a prompt, text beyond it may not.
const FIXTURE_DATA: &[&str] = &[
    "Work for T01",
    "Implement + E2E tests",
    "Slice T01",
    "First release",
    "count lines",
];

/// Longest run of plain English-looking words (letters only) left once the sentinels are gone.
/// Data in these fixtures never has two such words in a row, so a run of two or more is text
/// that Rust wrote.
fn rust_sentence(text: &str) -> Option<String> {
    // Words the fixtures themselves put in as data (titles, descriptions, model replies).
    let mut text = text.to_string();
    for data in FIXTURE_DATA {
        text = text.replace(data, " | ");
    }
    let mut cleaned = String::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("[[") {
        cleaned.push_str(&rest[..start]);
        cleaned.push_str(" | ");
        rest = match rest[start..].find("]]") {
            Some(end) => &rest[start + end + 2..],
            None => "",
        };
    }
    cleaned.push_str(rest);
    let mut run: Vec<&str> = Vec::new();
    for token in cleaned.split_whitespace() {
        if token.len() >= 2 && token.chars().all(|c| c.is_ascii_alphabetic()) {
            run.push(token);
            if run.len() >= 2 {
                return Some(run.join(" "));
            }
        } else {
            run.clear();
        }
    }
    None
}

fn assert_no_rust_text(kind: &str, prompt: &str) {
    assert!(prompt.contains("[[S:"), "{kind}: no sentinel in\n{prompt}");
    if let Some(sentence) = rust_sentence(prompt) {
        panic!("{kind}: the prompt carries text that is in no template: `{sentence}`\n{prompt}");
    }
}

fn prompt_file(repo: &Path, name: &str) -> PathBuf {
    repo.join(".prism/prompts").join(format!("{name}.md"))
}

type ReplyFn = Box<dyn Fn(&str, &str, usize) -> Result<String, HarnessError> + Send + Sync>;

/// A planner stand-in for plan generation: answers with text, records its prompts.
struct TextHarness {
    prompts: Mutex<Vec<(String, String)>>,
    reply: ReplyFn,
}

impl TextHarness {
    fn new(
        reply: impl Fn(&str, &str, usize) -> Result<String, HarnessError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            prompts: Mutex::new(Vec::new()),
            reply: Box::new(reply),
        }
    }
    fn calls(&self) -> Vec<(String, String)> {
        self.prompts.lock().unwrap().clone()
    }
    fn steps(&self) -> Vec<String> {
        self.calls().into_iter().map(|(step, _)| step).collect()
    }
}

impl HarnessAdapter for TextHarness {
    fn name(&self) -> &str {
        "text-planner"
    }
    fn build_command(&self, inv: &HarnessInvocation) -> HarnessCommandSpec {
        HarnessCommandSpec {
            program: PathBuf::from("text-planner"),
            args: vec![],
            working_dir: inv.working_dir.clone(),
            env: inv.env.clone(),
        }
    }
    fn invoke(&self, inv: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        let step = {
            let phase = env_val(inv, "PRISM_EXECUTION_PHASE");
            if phase == "plan_generation" {
                env_val(inv, "PRISM_PLAN_STEP")
            } else {
                phase
            }
        };
        let index = {
            let mut prompts = self.prompts.lock().unwrap();
            prompts.push((step.clone(), inv.prompt.clone()));
            prompts.len() - 1
        };
        let text = (self.reply)(&step, &inv.prompt, index)?;
        Ok(HarnessOutput {
            exit_code: Some(0),
            stdout: format!("{text}\n{{\"signal\":\"advance\",\"summary\":\"ok\"}}"),
            stderr: String::new(),
            signal: AgentSignal::Advance {
                setup_commands_add: Vec::new(),
                same_failure_as_last: false,
                target_state: None,
                summary: "ok".into(),
                notes: None,
            },
            usage: None,
            session_id: None,
            permission_denials: vec![],
        })
    }
    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        Ok(vec![])
    }
}

fn outline_reply(epics: &[&str]) -> String {
    let epics: Vec<serde_json::Value> = epics
        .iter()
        .map(|id| {
            serde_json::json!({"id": id, "title": format!("Area {id}"), "scope": "scope", "milestone_id": "m1", "depends_on": []})
        })
        .collect();
    let value = serde_json::json!({
        "spec_markdown": "# Spec\n\n## Stack\nS1\n\n## Conventions\nC1\n",
        "stack": "S1",
        "stack_justification": "simple",
        "project_id": "demo",
        "domain_profile": "cli_script",
        "architectural_layers": ["Core", "CLI"],
        "output_layers": ["CLI"],
        "gate_commands": ["full-gate"],
        "conventions": {
            "source_roots": ["app/src", "app/tests"],
            "module_naming": "snake_case",
            "test_location": "app/tests",
            "test_naming": "test_*.x",
            "entry_points": ["app/src/main.x"],
            "shared_files": ["app/src/main.x"]
        },
        "setup_commands": ["install-deps"],
        "prerequisites": [{"name": "toolchain", "check": "check-toolchain", "install_hint": "Install the toolchain from its website."}],
        "launch_config": {
            "stable": {"command": "run", "args": [], "cwd": ".", "env": {}, "description": "d"},
            "experimental": {"command": "run", "args": [], "cwd": ".", "env": {}, "description": "d"}
        },
        "milestones": [{"id": "m1", "version": "v0.1.0", "label": "first"}],
        "epics": epics
    });
    format!("```json\n{value}\n```")
}

fn area_reply(epic: &str, path: &str) -> String {
    let value = serde_json::json!({
        "epic_id": epic,
        "slices": [{
            "key": format!("{}-a", epic.to_lowercase()),
            "title": format!("Do {epic}"),
            "description": "build it",
            "acceptance_criteria": ["it works"],
            "owned_paths": [path],
            "layers_impacted": ["Core", "CLI"],
            "depends_on": [],
            "gate_commands": [format!("test-{epic}")],
            "requires": ["toolchain"]
        }]
    });
    format!("```json\n{value}\n```")
}

fn request() -> PlanRequest {
    PlanRequest {
        project_name: "Demo".into(),
        target_user: "people".into(),
        core_workflows: "count lines".into(),
        constraints: "none".into(),
        ..PlanRequest::default()
    }
}

fn plan_config(repo: &Path) -> PrismConfig {
    PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap()
}

// ---------------------------------------------------------------------------------------------
// Guard: no prompt text is assembled from Rust string literals
// ---------------------------------------------------------------------------------------------

#[test]
fn with_every_template_a_sentinel_no_dispatch_kind_carries_text_from_rust() {
    // 1. A run: fresh steps, a resumed session with a delta prompt, an injected note, the
    //    milestone check.
    let repo = init_workspace(
        "guard-run",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        Some("m1"),
    );
    sentinelize(&repo);
    let qa_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "perform_qa"
                && qa_runs.fetch_add(1, Ordering::SeqCst) == 0
            {
                return regress("implement", "nope");
            }
            advance("ok")
        }),
    )
    .with_sessions();
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let calls = harness.dispatches();
    assert_eq!(
        calls.len(),
        5,
        "implement, qa, implement (resumed), qa (resumed), milestone"
    );
    assert!(calls[0]
        .prompt
        .contains("[[S:.prism/prompts/slice/frame.md]]"));
    assert!(calls[0]
        .prompt
        .contains("[[S:.prism/prompts/shared/rules.md]]"));
    assert!(calls[0]
        .prompt
        .contains("[[AGENT:.prism/agents/implementer.md]]"));
    assert!(
        calls[1].prompt.contains("[[L:thread]]"),
        "{}",
        calls[1].prompt
    );
    assert!(calls[2]
        .prompt
        .contains("[[S:.prism/prompts/slice/resume.md]]"));
    assert!(calls[2]
        .prompt
        .contains("[[S:.prism/prompts/notes/regression-feedback.md]]"));
    assert!(calls[4]
        .prompt
        .contains("[[S:.prism/prompts/milestone/verify.md]]"));
    for (idx, call) in calls.iter().enumerate() {
        assert_no_rust_text(
            &format!("run dispatch {idx} ({})", call.state),
            &call.prompt,
        );
    }
    // The skill file dropped into the worktree is a template too.
    let skill = fs::read_to_string(repo.join(".prism/skills/prism-orchestrator-cli/SKILL.md"))
        .or_else(|_| {
            // Location differs per harness; find whatever was generated in the workspace.
            let mut found = Err(std::io::Error::other("no skill file"));
            for entry in walk(&repo.join(".prism")) {
                if fs::read_to_string(&entry)
                    .is_ok_and(|t| t.contains("[[S:.prism/prompts/skill/prism-cli.md]]"))
                {
                    found = fs::read_to_string(&entry);
                }
            }
            found
        });
    if let Ok(skill) = skill {
        assert_no_rust_text("skill file", &skill);
    }
    let _ = fs::remove_dir_all(&repo);

    // 2. The planner pass, an availability probe and a limit cross-check.
    let states = E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"gate\"]",
    );
    let repo = init_workspace(
        "guard-planner",
        &Cfg {
            runner: "backoff_secs = []\nusage_probe_secs = [1]\nlimit_cross_check = { harness = \"pi\", model = \"x\" }",
            extra: "[roles.planner]\nharness = \"codex\"\nmodel = \"big\"\n",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let config_path = repo.join("prism.config.toml");
    fs::write(
        &config_path,
        fs::read_to_string(&config_path)
            .unwrap()
            .replace("max_replans_per_subject = 0", "max_replans_per_subject = 1"),
    )
    .unwrap();
    sentinelize(&repo);
    let planner_calls = AtomicUsize::new(0);
    let registry = FakeRegistry::default()
        .with(FakeHarness::always_advance("opencode"))
        .with(FakeHarness::always_advance("pi"))
        .with(FakeHarness::new(
            "codex",
            Box::new(move |inv, _| {
                let probing = env_val(inv, "PRISM_EXECUTION_PHASE") == "usage_probe";
                if !probing && planner_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    return failure(1, "", "You've hit your usage limit.");
                }
                Ok(AgentSignal::Blocked {
                    reason: "ask".into(),
                    notes: None,
                    kind: None,
                })
            }),
        ));
    prism_core::run_orchestrator_with_registry(&repo, &opts(1), &registry, &Red).unwrap();
    let codex = registry.get("codex").calls();
    let planner = codex.iter().find(|c| c.state == "planner").unwrap();
    assert!(planner
        .prompt
        .contains("[[S:.prism/prompts/planner/intervention.md]]"));
    assert!(planner
        .prompt
        .contains("[[S:.prism/prompts/planner/plan-summary.md]]"));
    assert!(
        planner
            .prompt
            .contains("[[S:.prism/prompts/planner/slice-rules.md]]"),
        "the planner pass reads the slice rules from the workspace"
    );
    assert_no_rust_text("planner pass", &planner.prompt);
    let probe = codex.iter().find(|c| c.phase == "usage_probe").unwrap();
    assert!(probe
        .prompt
        .starts_with("[[S:.prism/prompts/probe/usage-probe.md]]"));
    assert_no_rust_text("usage probe", &probe.prompt);
    let cross = registry
        .get("pi")
        .calls()
        .into_iter()
        .find(|c| c.phase == "limit_cross_check")
        .unwrap();
    assert!(cross
        .prompt
        .starts_with("[[S:.prism/prompts/probe/cross-check.md]]"));
    assert_no_rust_text("cross-check", &cross.prompt);
    let _ = fs::remove_dir_all(&repo);

    // 3. Plan generation: outline, an area with a lint repair, the merged-plan repair.
    let repo = init_workspace(
        "guard-plan",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    sentinelize(&repo);
    let planner = TextHarness::new(|step, _, _| {
        Ok(match step {
            s if s.starts_with("outline") => outline_reply(&["E1", "E2", "E3"]),
            // E1's first answer is outside the declared roots: its area needs a repair. E2 and
            // E3 own the same file: the merged plan needs a repair.
            "epic:E1" => area_reply("E1", "elsewhere/main.x"),
            "epic:E1 (repair)" => area_reply("E1", "app/src/skeleton.x"),
            s if s.starts_with("epic:") => area_reply(&s[5..7], "app/src/main.x"),
            _ => "```json\n{\"add_dependencies\": [], \"milestones\": []}\n```".to_string(),
        })
    });
    let scratch = temp_dir("guard-plan-scratch");
    generate_plan_with(
        &plan_config(&repo),
        &planner,
        &request(),
        &scratch,
        1,
        &|_| {},
        &PlanOptions {
            prompt_root: &repo,
            stage_dir: None,
            resume: false,
            registry: None,
            cancel: None,
        },
    )
    .expect("plan");
    let steps = planner.steps();
    for wanted in [
        "outline",
        "epic:E1",
        "epic:E1 (repair)",
        "epic:E2",
        "merge (repair)",
    ] {
        assert!(
            steps.iter().any(|s| s == wanted),
            "{wanted} missing from {steps:?}"
        );
    }
    for (step, prompt) in planner.calls() {
        let template = if step.starts_with("outline") {
            "plan/outline"
        } else if step.starts_with("epic") {
            "plan/area"
        } else if step == "budget" {
            "plan/budget"
        } else {
            "plan/merge-repair"
        };
        assert!(
            prompt.contains(&format!("[[S:.prism/prompts/{template}.md]]")),
            "{step}"
        );
        assert_no_rust_text(&format!("plan step {step}"), &prompt);
        if template == "plan/outline" {
            assert!(
                prompt.contains("[[AGENT:.prism/agents/spec-architect.md]]")
                    && prompt.contains("[[AGENT:.prism/agents/slice-planner.md]]"),
                "{step}: plan generation reads the workspace's planner markdown"
            );
        }
        if template == "plan/area" {
            // A capability area is cut into slices: the slice planner's markdown only.
            assert!(
                prompt.contains("[[AGENT:.prism/agents/slice-planner.md]]")
                    && !prompt.contains("[[AGENT:.prism/agents/spec-architect.md]]"),
                "{step}: the area prompt reads only the slice planner's markdown"
            );
        }
    }
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&scratch);
}

/// A command runner whose every command fails with output that is plainly data.
struct Red;

impl prism_core::CommandRunner for Red {
    fn run_command(&self, command: &str, _dir: &Path) -> prism_core::CommandExecutionLog {
        prism_core::CommandExecutionLog {
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
            command: command.to_string(),
            exit_code: Some(1),
            success: false,
            stdout: String::new(),
            stderr: "E42".into(),
        }
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out
}

#[test]
fn a_thread_with_every_board_record_kind_and_a_harness_retry_note_carries_no_rust_text() {
    let repo = init_workspace(
        "guard-thread",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    sentinelize(&repo);
    // One record of every kind, as the board file holds them.
    for (i, kind) in [
        BoardKind::Attempt,
        BoardKind::Handoff,
        BoardKind::Review,
        BoardKind::Gate,
        BoardKind::Comment,
        BoardKind::Decision,
        BoardKind::PlanChange,
    ]
    .into_iter()
    .enumerate()
    {
        append_board_entry(
            &repo,
            BoardEntry::new("T01", kind, "orchestrator", format!("[[P:seed:{i}]]"))
                .state("implement")
                .meta("command", "cmd1")
                .meta("exit_code", 1)
                .meta("output_tail", "x1")
                .meta("changed_files", vec!["a.rs"]),
        )
        .unwrap();
    }
    let calls = AtomicUsize::new(0);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            // Killed once: the retry note is injected into the next prompt.
            if env_val(inv, "PRISM_STATE_ID") == "implement"
                && calls.fetch_add(1, Ordering::SeqCst) == 0
            {
                return failure(143, "", "");
            }
            advance("ok")
        }),
    )
    .with_sessions();
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let dispatches = harness.dispatches();
    assert!(
        dispatches.iter().any(|c| c
            .prompt
            .contains("[[S:.prism/prompts/notes/harness-retry.md]]")),
        "a harness-retry note was sent"
    );
    assert!(
        dispatches.iter().any(|c| c.prompt.contains("[[P:seed:")),
        "the seeded thread reached an agent"
    );
    for (idx, call) in dispatches.iter().enumerate() {
        assert_no_rust_text(
            &format!("thread dispatch {idx} ({})", call.state),
            &call.prompt,
        );
    }
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn run_start_records_one_summary_of_written_prompt_files_and_board_show_uses_the_labels() {
    let repo = init_workspace(
        "start-summary",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::always_advance("opencode");
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let summaries: Vec<_> = state
        .events
        .iter()
        .filter(|e| {
            e.event_type == "info" && e.message.contains("written from the factory defaults")
        })
        .collect();
    assert_eq!(summaries.len(), 1, "one summary event");
    assert!(summaries[0]
        .message
        .contains(".prism/prompts/slice/frame.md"));

    // `prism board show` reads the workspace's editable wording.
    let shown = run_cli(["board", "show"], &repo).unwrap();
    assert!(shown.starts_with("PRISM board ("), "{shown}");
    let records = prompt_file(&repo, "board/records");
    let edited = fs::read_to_string(&records).unwrap().replace(
        "board_show_title: PRISM board",
        "board_show_title: Our board",
    );
    fs::write(&records, edited).unwrap();
    let shown = run_cli(["board", "show"], &repo).unwrap();
    assert!(shown.starts_with("Our board ("), "{shown}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn the_guard_itself_catches_a_sentence_from_rust() {
    assert_eq!(rust_sentence("[[S:a]] T01 [[S:b]] Slice T01 ok"), None);
    assert_eq!(
        rust_sentence("[[S:a]] Nothing new was recorded for T01").as_deref(),
        Some("Nothing new")
    );
    assert_eq!(
        rust_sentence("[[S:a]] T01 failed [[P:x:y]]").as_deref(),
        None,
        "one plain word next to data is not a sentence"
    );
    assert_eq!(
        rust_sentence("[[S:a]] T01 merged cleanly").as_deref(),
        Some("merged cleanly")
    );
}

// ---------------------------------------------------------------------------------------------
// Loading: disk on every dispatch, populate when missing, visible unknown placeholders
// ---------------------------------------------------------------------------------------------

#[test]
fn an_edit_made_while_a_run_is_in_progress_is_used_by_the_very_next_dispatch() {
    let repo = init_workspace(
        "live-edit",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let frame = prompt_file(&repo, "slice/frame");
    let rules = prompt_file(&repo, "shared/rules");
    let agent = repo.join(".prism/agents/qa.md");
    let repo_in_script = repo.clone();
    let (frame_s, rules_s, agent_s) = (frame.clone(), rules.clone(), agent.clone());
    let edited = std::sync::atomic::AtomicBool::new(false);
    let qa_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let state = env_val(inv, "PRISM_STATE_ID");
            if state == "implement" && !edited.swap(true, Ordering::SeqCst) {
                // While the first agent works, the user edits a frame, a role file and removes
                // another template altogether.
                assert!(repo_in_script
                    .join(".prism/prompts/slice/frame.md")
                    .is_file());
                let text = fs::read_to_string(&frame_s).unwrap();
                fs::write(
                    &frame_s,
                    format!("EDITED-MID-RUN {{{{tikcet.id}}}}\n{text}"),
                )
                .unwrap();
                fs::write(&agent_s, "QA INSTRUCTIONS V2\n").unwrap();
                fs::remove_file(&rules_s).unwrap();
            }
            // QA sends the slice back once, so the edited frame is used three times.
            if state == "perform_qa" && qa_runs.fetch_add(1, Ordering::SeqCst) == 0 {
                return regress("implement", "again");
            }
            advance("ok")
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let calls = harness.dispatches();
    assert!(!calls[0].prompt.contains("EDITED-MID-RUN"));
    let next = &calls[1].prompt;
    assert!(
        next.starts_with("EDITED-MID-RUN"),
        "the edit is in the next dispatch:\n{next}"
    );
    assert!(
        next.contains("QA INSTRUCTIONS V2"),
        "role files are read per dispatch too"
    );
    // The unknown placeholder is left visible, not dropped and not a crash...
    assert!(next.contains("{{tikcet.id}}"));
    // ...and the removed template was written again from the factory default and then read.
    assert!(next.contains("Work only in this folder"));
    assert!(rules.is_file());

    let board = read_board(&repo).unwrap();
    let populated: Vec<_> = board
        .iter()
        .filter(|e| e.meta_str("outcome") == Some("prompt_populated"))
        .collect();
    assert_eq!(populated.len(), 1);
    assert_eq!(
        populated[0].meta_str("file"),
        Some(".prism/prompts/shared/rules.md")
    );
    assert!(state.events.iter().any(|e| e.event_type == "info"
        && e.message.contains(".prism/prompts/shared/rules.md")
        && e.message.contains("factory default")));
    let warnings: Vec<_> = state
        .events
        .iter()
        .filter(|e| e.event_type == "warning" && e.message.contains("{{tikcet.id}}"))
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "reported once, naming the file and the placeholder"
    );
    assert!(warnings[0]
        .message
        .contains(".prism/prompts/slice/frame.md"));

    // The user's edit is still there after the run: nothing overwrote it.
    assert!(fs::read_to_string(&frame)
        .unwrap()
        .starts_with("EDITED-MID-RUN"));
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.prompt.contains("{{tikcet.id}}"))
            .count(),
        3,
        "three dispatches used the edited frame, one warning was raised"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn prompts_list_diff_and_restore_and_init_reports_problems() {
    let repo = init_workspace(
        "prompts-cli",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    // Validation populates what is missing and touches nothing that exists.
    let out = run_cli(["init"], &repo).unwrap();
    assert!(out.contains("Written from factory defaults"), "{out}");
    assert!(out.contains(".prism/prompts/slice/frame.md"), "{out}");
    let list = run_cli(["prompts", "list"], &repo).unwrap();
    assert!(
        list.contains("default   .prism/prompts/slice/frame.md"),
        "{list}"
    );
    assert!(!list.contains("modified  .prism/prompts/"), "{list}");
    // The fixture's own role files have no factory default.
    assert!(list.contains("custom    .prism/agents/qa.md"), "{list}");

    let frame = prompt_file(&repo, "slice/frame");
    let default = fs::read_to_string(&frame).unwrap();
    let edited = default
        .replace("\ntask:\n", "\n# Our task {{no.such.value}}\n")
        .replace("signal", "sgnl");
    fs::write(&frame, &edited).unwrap();

    let list = run_cli(["prompts", "list"], &repo).unwrap();
    assert!(
        list.contains("modified  .prism/prompts/slice/frame.md"),
        "{list}"
    );
    assert!(
        list.contains("unknown placeholder {{no.such.value}}"),
        "{list}"
    );
    let diff = run_cli(["prompts", "diff", "slice/frame"], &repo).unwrap();
    assert!(
        diff.contains("- task:") && diff.contains("+ # Our task {{no.such.value}}"),
        "{diff}"
    );
    assert!(run_cli(["prompts", "diff", "shared/rules.md"], &repo)
        .unwrap()
        .contains("is the factory default"));
    assert!(run_cli(["prompts", "diff", "nope"], &repo).is_err());

    // init: unknown placeholders by file and name; a WARNING (not a failure) when the signal
    // format is gone. And it does not overwrite the edit.
    let out = run_cli(["init"], &repo).unwrap();
    assert!(
        out.contains(
            "WARNING: .prism/prompts/slice/frame.md uses the placeholder {{no.such.value}}"
        ),
        "{out}"
    );
    assert!(
        out.contains("WARNING: .prism/prompts/slice/frame.md no longer mentions the signal format"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(&frame).unwrap(), edited);
    // Neither does a run.
    let harness = FakeHarness::always_advance("opencode");
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(fs::read_to_string(&frame).unwrap(), edited);
    assert!(harness.dispatches()[0]
        .prompt
        .contains("# Our task {{no.such.value}}"));

    // Only an explicit restore puts the factory default back.
    let rules = prompt_file(&repo, "shared/rules");
    fs::write(&rules, "my rules\n").unwrap();
    let out = run_cli(["prompts", "restore", "slice/frame"], &repo).unwrap();
    assert!(
        out.contains("restored .prism/prompts/slice/frame.md"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(&frame).unwrap(), default);
    assert_eq!(
        fs::read_to_string(&rules).unwrap(),
        "my rules\n",
        "one file only"
    );
    let out = run_cli(["prompts", "restore", "--all"], &repo).unwrap();
    assert!(
        out.contains("restored .prism/prompts/shared/rules.md"),
        "{out}"
    );
    assert!(out.contains("file(s) restored"), "{out}");
    assert_eq!(
        run_cli(["prompts", "restore", "--all"], &repo)
            .unwrap()
            .trim(),
        "0 file(s) restored to the factory default."
    );
    assert!(run_cli(["prompts", "frobnicate"], &repo).is_err());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn every_template_file_is_documented_with_its_placeholders() {
    let readme = TEMPLATES
        .iter()
        .find(|t| t.group == "docs")
        .unwrap()
        .default;
    for def in TEMPLATES
        .iter()
        .filter(|t| !matches!(t.group, "docs" | "agents"))
    {
        let short = def.path.trim_start_matches(".prism/prompts/");
        assert!(readme.contains(short), "README.md does not list {short}");
        for name in prompts::placeholders(def.default) {
            if matches!(name.as_str(), "item" | "index") || name.starts_with("> ") {
                continue;
            }
            // Row fields and `conv.*` are documented as a group.
            let documented = readme.contains(&format!("`{name}`"))
                || (name.starts_with("conv.") && readme.contains("conv."));
            assert!(
                documented,
                "README.md does not document `{name}` of {short}"
            );
        }
    }
}

#[test]
fn the_planner_guidance_files_are_project_neutral_and_carry_the_owners_rules() {
    let get = |name: &str| {
        TEMPLATES
            .iter()
            .find(|t| t.path == format!(".prism/agents/{name}"))
            .unwrap()
            .default
    };
    let architect = get("spec-architect.md");
    assert!(architect.contains("recommend Rust with Tauri"));
    assert!(architect.contains("standalone, self-contained executable"));
    assert!(architect.contains("name the alternative considered"));
    assert!(architect.contains("The brief wins"));
    assert!(architect.contains("build and run that single binary"));
    let planner = get("slice-planner.md");
    for needle in [
        "ONE user-visible capability",
        "At most 3 acceptance criteria",
        "skeleton",
        "Choosing the structure",
        "source root",
        "never install system packages",
    ] {
        assert!(
            planner.contains(needle),
            "slice-planner.md lacks `{needle}`"
        );
    }
    // Neither describes PRISM's own internals any more.
    for text in [architect, planner] {
        for word in ["make_it_red", "perform_qa", "vision_e2e", "Facet", "Kanban"] {
            assert!(
                !text.contains(word),
                "planner guidance still mentions {word}"
            );
        }
    }
}

// =============================================================================================
// Part B: plan generation (layout, environment, gates, resume)
// =============================================================================================

fn plan_options<'a>(root: &'a Path, stage: Option<&'a Path>, resume: bool) -> PlanOptions<'a> {
    PlanOptions {
        prompt_root: root,
        stage_dir: stage,
        resume,
        registry: None,
        cancel: None,
    }
}

#[test]
fn conventions_reach_every_area_verbatim_and_the_layout_lint_goes_through_the_repair_round() {
    let repo = init_workspace(
        "plan-conv",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let outline_calls = AtomicUsize::new(0);
    let planner = TextHarness::new(move |step, _, _| {
        Ok(match step {
            // The first outline declares no layout at all.
            "outline" => {
                outline_calls.fetch_add(1, Ordering::SeqCst);
                outline_reply(&["E1", "E2", "E3"]).replace("\"app/src\",\"app/tests\"", "")
            }
            "outline (repair)" => {
                outline_reply(&["E1", "E2", "E3"]).replace("## Conventions\\nC1\\n", "")
            }
            "epic:E1" => area_reply("E1", "lib/other/main.x"),
            "epic:E1 (repair)" => area_reply("E1", "app/src/skeleton.x"),
            "epic:E2" => area_reply("E2", "app/src/two.x"),
            s if s.starts_with("epic:") => area_reply(&s[5..7], "app/tests/test_three.x"),
            _ => "```json\n{}\n```".to_string(),
        })
    });
    let scratch = temp_dir("plan-conv-scratch");
    let plan = generate_plan_with(
        &plan_config(&repo),
        &planner,
        &request(),
        &scratch,
        2,
        &|_| {},
        &plan_options(&repo, None, false),
    )
    .expect("plan");

    let calls = planner.calls();
    let prompt_of = |step: &str| {
        calls
            .iter()
            .find(|(s, _)| s == step)
            .map(|(_, p)| p.clone())
            .unwrap_or_else(|| panic!("no call {step}"))
    };
    // Stage 1 asks for the block and for the environment; the missing layout is repaired.
    let outline = prompt_of("outline");
    for needle in [
        "`conventions`",
        "source_roots",
        "setup_commands",
        "prerequisites",
        "install_hint",
    ] {
        assert!(outline.contains(needle), "outline prompt lacks {needle}");
    }
    assert!(prompt_of("outline (repair)").contains("no_source_roots"));
    // Every area call gets exactly the same conventions block.
    let block = |prompt: &str| {
        let start = prompt
            .find("- Conventions (fixed")
            .expect("conventions block");
        let end = prompt[start..].find("\n- Specification:").unwrap();
        prompt[start..start + end].to_string()
    };
    let first = block(&prompt_of("epic:E1"));
    assert!(first.contains("app/src, app/tests"));
    assert!(first.contains("test_*.x") && first.contains("snake_case"));
    assert!(first.contains("Shared hot-spot files") && first.contains("app/src/main.x"));
    for step in ["epic:E2", "epic:E3", "epic:E1 (repair)"] {
        assert_eq!(
            block(&prompt_of(step)),
            first,
            "{step} got a different layout"
        );
    }
    // A path outside the declared roots is a lint finding that goes through the repair round.
    let repair = prompt_of("epic:E1 (repair)");
    assert!(repair.contains("path_outside_roots") && repair.contains("lib/other/main.x"));
    assert!(plan
        .dag
        .tickets
        .iter()
        .all(|t| t.owned_paths.iter().all(|p| p.starts_with("app/"))));
    assert!(!plan.warnings.iter().any(|w| w.code == "path_outside_roots"));

    // The layout is written into the spec and carried by the plan, with the environment.
    assert!(
        plan.prd_markdown.contains("## Conventions"),
        "{}",
        plan.prd_markdown
    );
    assert!(plan.prd_markdown.contains("app/src, app/tests"));
    assert_eq!(
        plan.dag.conventions.source_roots,
        vec!["app/src", "app/tests"]
    );
    assert_eq!(plan.dag.conventions.shared_files, vec!["app/src/main.x"]);
    assert_eq!(plan.dag.setup_commands, vec!["install-deps"]);
    assert_eq!(plan.dag.prerequisites[0].name, "toolchain");
    assert!(plan.dag.prerequisites[0].install_hint.contains("website"));
    for ticket in &plan.dag.tickets {
        assert_eq!(ticket.requires, vec!["toolchain"]);
        assert_eq!(
            ticket.gate_commands.len(),
            1,
            "per-slice gate carried into the ticket"
        );
    }
    // The plan round-trips through the DAG file with the new fields.
    let json = serde_json::to_string(&plan.dag).unwrap();
    let back: prism_core::TicketDag = serde_json::from_str(&json).unwrap();
    assert_eq!(back.setup_commands, plan.dag.setup_commands);
    assert_eq!(
        back.tickets[0].gate_commands,
        plan.dag.tickets[0].gate_commands
    );
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&scratch);
}

#[test]
fn slice_gates_must_be_given_for_every_slice_or_for_none() {
    let dag: prism_core::TicketDag = serde_json::from_value(serde_json::json!({
        "project_id": "p", "project_name": "P",
        "architectural_layers": ["Core"], "output_layers": ["Core"],
        "tickets": [
            {"id": "A", "title": "a", "description": "d", "status": "queued", "layers_impacted": ["Core"],
             "implementation_state": "implement", "model_assignment": {"model": "m", "rationale": ""},
             "worktree_branch": null, "milestone_id": null, "acceptance_criteria": ["x"],
             "owned_paths": ["a"], "gate_commands": ["test-a"]},
            {"id": "B", "title": "b", "description": "d", "status": "queued", "layers_impacted": ["Core"],
             "implementation_state": "implement", "model_assignment": {"model": "m", "rationale": ""},
             "worktree_branch": null, "milestone_id": null, "acceptance_criteria": ["x"],
             "owned_paths": ["b"]}
        ]
    }))
    .unwrap();
    let findings = prism_core::lint_plan(&dag, &["gate".to_string()], &Default::default());
    assert!(findings
        .iter()
        .any(|f| f.code == "missing_slice_gate" && f.subject == "B"));
    let mut all = dag.clone();
    all.tickets[1].gate_commands = vec!["test-b".into()];
    assert!(
        !prism_core::lint_plan(&all, &["gate".to_string()], &Default::default())
            .iter()
            .any(|f| f.code == "missing_slice_gate")
    );
}

#[test]
fn a_failed_capability_area_keeps_the_finished_stages_and_resume_continues_from_them() {
    let repo = init_workspace(
        "plan-resume",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let stage = repo.join(prism_core::PLAN_STAGE_REL_DIR);
    let scratch = temp_dir("plan-resume-scratch");
    let reply = |fail_e2: bool| {
        move |step: &str, _: &str, _: usize| -> Result<String, HarnessError> {
            match step {
                s if s.starts_with("outline") => Ok(outline_reply(&["E1", "E2"])),
                "epic:E1" => Ok(area_reply("E1", "app/src/one.x")),
                "epic:E2" if fail_e2 => Err(HarnessError::NonZeroExit {
                    binary: "p".into(),
                    exit_code: Some(1),
                    stdout: String::new(),
                    stderr: "segmentation fault".into(),
                }),
                "epic:E2" => Ok(area_reply("E2", "app/src/two.x")),
                _ => Ok("```json\n{}\n```".to_string()),
            }
        }
    };
    let broken = TextHarness::new(reply(true));
    let err = generate_plan_with(
        &plan_config(&repo),
        &broken,
        &request(),
        &scratch,
        1,
        &|_| {},
        &plan_options(&repo, Some(&stage), false),
    )
    .unwrap_err();
    assert!(err.to_string().contains("E2"), "{err}");
    assert!(stage.join("outline.json").is_file(), "the outline is kept");
    assert!(
        stage.join("area-E1.json").is_file(),
        "the finished area is kept"
    );
    assert!(!stage.join("area-E2.json").exists());

    // Resume: only the area that failed is planned again.
    let fixed = TextHarness::new(reply(false));
    let progress: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let plan = generate_plan_with(
        &plan_config(&repo),
        &fixed,
        &request(),
        &scratch,
        1,
        &|p| progress.lock().unwrap().push(p.describe()),
        &plan_options(&repo, Some(&stage), true),
    )
    .expect("resumed plan");
    assert_eq!(
        fixed.steps(),
        vec!["epic:E2", "budget"],
        "outline and E1 were not dispatched again"
    );
    assert_eq!(plan.dag.tickets.len(), 2);
    let progress = progress.into_inner().unwrap();
    assert!(progress
        .iter()
        .any(|p| p == "Kept from the earlier attempt: outline"));
    assert!(progress
        .iter()
        .any(|p| p == "Kept from the earlier attempt: area E1"));

    // Without --resume, or for another request, nothing is reused.
    let fresh = TextHarness::new(reply(false));
    generate_plan_with(
        &plan_config(&repo),
        &fresh,
        &request(),
        &scratch,
        1,
        &|_| {},
        &plan_options(&repo, Some(&stage), false),
    )
    .unwrap();
    assert_eq!(fresh.steps()[0], "outline");
    let other = TextHarness::new(reply(false));
    let mut changed = request();
    changed.constraints = "use something else".into();
    generate_plan_with(
        &plan_config(&repo),
        &other,
        &changed,
        &scratch,
        1,
        &|_| {},
        &plan_options(&repo, Some(&stage), true),
    )
    .unwrap();
    assert_eq!(other.steps()[0], "outline", "another request starts over");

    // The CLI flag reaches the same machinery.
    let out = prism_core::cli::run_plan_generate_with_adapter(
        &[
            "--name",
            "Demo",
            "--user",
            "people",
            "--workflows",
            "count lines",
            "--constraints",
            "use something else",
            "--workspace",
            repo.to_str().unwrap(),
            "--dry-run",
            "--resume",
        ],
        &repo,
        &TextHarness::new(|step, _, _| {
            // The budget step runs after the kept stages; it has no stage of its own.
            if step == "budget" {
                return Ok("{}".to_string());
            }
            panic!("everything is kept, yet {step} was dispatched")
        }),
    )
    .expect("dry run from kept stages");
    assert!(out.contains("slices: 2"), "{out}");
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&scratch);
}

#[test]
fn a_usage_limit_during_plan_generation_waits_and_continues_or_falls_back() {
    // Waiting: the only pair is out of usage once; generation probes and carries on.
    let repo = init_workspace(
        "plan-limit",
        &Cfg {
            runner: "usage_probe_secs = [1]",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let scratch = temp_dir("plan-limit-scratch");
    let planner = TextHarness::new(|step, _, index| match (step, index) {
        (_, 0) => Err(HarnessError::NonZeroExit {
            binary: "p".into(),
            exit_code: Some(1),
            stdout: String::new(),
            stderr: "You've hit your usage limit.".into(),
        }),
        (s, _) if s.starts_with("outline") => Ok(outline_reply(&["E1"])),
        ("usage_probe", _) => Ok("OK".into()),
        _ => Ok(area_reply("E1", "app/src/one.x")),
    });
    let progress: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let plan = generate_plan_with(
        &plan_config(&repo),
        &planner,
        &request(),
        &scratch,
        1,
        &|p| progress.lock().unwrap().push(p.describe()),
        &plan_options(&repo, None, false),
    )
    .expect("the plan is generated after the wait");
    assert_eq!(
        planner.steps(),
        vec!["outline", "usage_probe", "outline", "epic:E1", "budget"]
    );
    assert!(progress
        .lock()
        .unwrap()
        .iter()
        .any(|p| p.starts_with("Waiting for usage: opencode / plan-model")));
    assert!(plan.planning_calls.iter().any(|c| c.label == "usage probe"));
    assert!(
        fs::read_dir(repo.join(prism_core::LIMIT_CAPTURES_REL_DIR))
            .map(|d| d.count())
            .unwrap_or(0)
            >= 1,
        "the limit is captured as in a run"
    );
    let _ = fs::remove_dir_all(&repo);

    // Falling back: the planner role names a fallback pair, and the registry has it.
    struct Two(TextHarness, TextHarness);
    impl prism_core::HarnessRegistry for Two {
        fn adapter<'a>(
            &'a self,
            harness: &str,
        ) -> Result<std::sync::Arc<dyn HarnessAdapter + Send + Sync + 'a>, HarnessError> {
            struct Ref<'a>(&'a TextHarness);
            impl HarnessAdapter for Ref<'_> {
                fn name(&self) -> &str {
                    self.0.name()
                }
                fn build_command(&self, i: &HarnessInvocation) -> HarnessCommandSpec {
                    self.0.build_command(i)
                }
                fn invoke(&self, i: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
                    self.0.invoke(i)
                }
                fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
                    Ok(vec![])
                }
            }
            Ok(std::sync::Arc::new(Ref(if harness == "pi" {
                &self.1
            } else {
                &self.0
            })))
        }
    }
    let repo = init_workspace(
        "plan-fallback",
        &Cfg {
            extra: "[roles.planner]\nharness = \"opencode\"\nmodel = \"plan-model\"\nfallback = { harness = \"pi\", model = \"alt\" }\n",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let registry = Two(
        TextHarness::new(|_, _, _| {
            Err(HarnessError::NonZeroExit {
                binary: "p".into(),
                exit_code: Some(1),
                stdout: String::new(),
                stderr: "429 Too Many Requests".into(),
            })
        }),
        TextHarness::new(|step, _, _| {
            Ok(if step.starts_with("outline") {
                outline_reply(&["E1"])
            } else {
                area_reply("E1", "app/src/one.x")
            })
        }),
    );
    let plan = generate_plan_with(
        &plan_config(&repo),
        &registry.0,
        &request(),
        &scratch,
        1,
        &|_| {},
        &PlanOptions {
            prompt_root: &repo,
            stage_dir: None,
            resume: false,
            registry: Some(&registry),
            cancel: None,
        },
    )
    .expect("the fallback pair plans");
    assert_eq!(
        registry.0.steps(),
        vec!["outline"],
        "one failed call, then never again"
    );
    assert_eq!(registry.1.steps(), vec!["outline", "epic:E1", "budget"]);
    assert!(plan.planning_calls.iter().all(|c| c.model == "alt"));
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&scratch);
}

// =============================================================================================
// Part B: environment and gates in a run
// =============================================================================================

fn patch_dag(repo: &Path, patch: impl FnOnce(&mut serde_json::Value)) {
    let path = repo.join(".prism/tickets-dag.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    patch(&mut value);
    fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    run_git(repo, &["commit", "-q", "-am", "plan"]);
}

#[test]
fn setup_runs_once_per_checkout_slice_gates_run_at_review_and_a_missing_tool_holds_only_its_tickets(
) {
    let states = E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"full-gate\"]",
    );
    let repo = init_workspace(
        "env",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &[])],
        Some("m1"),
    );
    patch_dag(&repo, |dag| {
        dag["setup_commands"] = serde_json::json!(["install-deps"]);
        dag["prerequisites"] = serde_json::json!([
            {"name": "toolchain", "check": "test -f toolchain.ok", "install_hint": "Install the toolchain from its website."}
        ]);
        dag["tickets"][0]["requires"] = serde_json::json!(["toolchain"]);
        dag["tickets"][0]["gate_commands"] = serde_json::json!(["test-T01"]);
        dag["tickets"][1]["gate_commands"] = serde_json::json!(["test-T02"]);
    });
    let marker = repo.join("toolchain.ok");
    let marker_in_commands = marker.clone();
    let commands = FakeCommands::new(Box::new(move |cmd, _| {
        i32::from(cmd.starts_with("test -f") && !marker_in_commands.exists())
    }));
    let harness = FakeHarness::always_advance("opencode");

    // The tool is missing: T01 waits for the person, T02 is built, checked and merged.
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.missing_prerequisites, vec!["toolchain"]);
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, prism_core::TicketStatus::AwaitingHuman);
    assert_eq!(t01.missing_prerequisites, vec!["toolchain"]);
    assert!(t01.escalation.is_none(), "waiting on you, not failed");
    assert_eq!(
        state.tickets["T02"].status,
        prism_core::TicketStatus::Verified
    );
    assert_eq!(state.status, RunStatus::Paused);
    assert!(
        harness.states_for("T01").is_empty(),
        "nothing was dispatched for the held ticket"
    );
    let board = read_board(&repo).unwrap();
    let note = board
        .iter()
        .find(|e| e.subject == "T01" && e.meta_str("outcome") == Some("missing_prerequisite"))
        .expect("the board explains the wait");
    assert!(note
        .body
        .contains("toolchain: Install the toolchain from its website."));
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "warning" && e.message.contains("toolchain is not installed")));
    // Setup ran once in T02's worktree although two agents were dispatched there; its own
    // gate ran at the review step and the full gate before the merge.
    let log = commands.log();
    assert_eq!(commands.count("install-deps"), 1, "{log:?}");
    assert_eq!(commands.count("test-T02"), 1, "{log:?}");
    assert_eq!(commands.count("full-gate"), 1, "{log:?}");
    assert_eq!(commands.count("test-T01"), 0);
    let position = |cmd: &str| log.iter().position(|c| c == cmd).unwrap();
    assert!(position("install-deps") < position("test-T02"));
    assert!(position("test-T02") < position("full-gate"));
    let qa = harness
        .dispatches()
        .into_iter()
        .find(|c| c.ticket == "T02" && c.state == "perform_qa")
        .unwrap();
    assert!(qa.prompt.lines().any(|l| l == "test-T02") && !qa.prompt.contains("full-gate"));
    // Submitting is not how this wait ends.
    assert!(prism_core::submit_ticket(&repo, "T01", "done")
        .unwrap_err()
        .to_string()
        .contains("prism doctor"));

    // `prism doctor` says what is missing in plain language (it runs the real check).
    let doctor = run_cli(["doctor"], &repo).unwrap();
    assert!(doctor.contains("[MISSING] toolchain"), "{doctor}");
    assert!(
        doctor.contains("Install the toolchain from its website."),
        "{doctor}"
    );

    // The person installs it: the next run takes T01 through and verifies the milestone.
    fs::write(&marker, "").unwrap();
    assert!(run_cli(["doctor"], &repo)
        .unwrap()
        .contains("[ok] toolchain"));
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert!(state.missing_prerequisites.is_empty());
    assert!(state.tickets["T01"].missing_prerequisites.is_empty());
    assert_eq!(commands.count("test-T01"), 1);
    assert_eq!(
        commands.count("install-deps"),
        3,
        "T02's worktree, T01's worktree and the milestone checkout: {:?}",
        commands.log()
    );
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_failing_setup_command_blocks_the_ticket_before_any_agent_is_dispatched() {
    let repo = init_workspace(
        "setup-red",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    patch_dag(&repo, |dag| {
        dag["setup_commands"] = serde_json::json!(["install-deps"]);
    });
    let harness = FakeHarness::always_advance("opencode");
    let state = run_orchestrator(
        &repo,
        &opts(1),
        &harness,
        &FakeCommands::new(Box::new(|_, _| 3)),
    )
    .unwrap();
    assert!(harness.dispatches().is_empty());
    let esc = state.tickets["T01"].escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "setup_failed");
    assert!(
        esc.reason.contains("`install-deps` failed (exit 3)"),
        "{}",
        esc.reason
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_skeleton_slice_runs_no_setup_commands_because_it_creates_the_manifests() {
    let repo = init_workspace(
        "setup-skeleton",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    patch_dag(&repo, |dag| {
        dag["setup_commands"] = serde_json::json!(["install-deps"]);
        dag["tickets"][0]["kind"] = serde_json::json!("skeleton");
    });
    let harness = FakeHarness::always_advance("opencode");
    let ran = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = ran.clone();
    let state = run_orchestrator(
        &repo,
        &opts(1),
        &harness,
        &FakeCommands::new(Box::new(move |cmd, _| {
            seen.lock().unwrap().push(cmd.to_string());
            // The setup command would fail: the skeleton has not created the manifest yet.
            if cmd == "install-deps" {
                3
            } else {
                0
            }
        })),
    )
    .unwrap();
    assert!(
        !harness.dispatches().is_empty(),
        "the skeleton was dispatched"
    );
    assert!(
        !ran.lock().unwrap().iter().any(|c| c == "install-deps"),
        "setup ran for a skeleton slice: {:?}",
        ran.lock().unwrap()
    );
    assert!(state.tickets["T01"]
        .escalation
        .as_ref()
        .is_none_or(|e| e.kind != "setup_failed"));
    let _ = fs::remove_dir_all(&repo);
}

// =============================================================================================
// Part C: loose ends
// =============================================================================================

#[test]
fn a_milestone_scope_commands_step_runs_its_commands_and_dispatches_no_agent() {
    let states = r#"
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/qa.md"

[[state_machines.implementation.states]]
id = "release"
kind = "commands"
scope = "milestone"
label = "Release check"
required_commands = ["release-check"]
"#;
    let repo = init_workspace(
        "milestone-commands",
        &Cfg {
            states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        Some("m1"),
    );
    PrismConfig::load_from_file(repo.join("prism.config.toml"))
        .unwrap()
        .validate(&repo)
        .expect("valid");
    let harness = FakeHarness::always_advance("opencode");
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    assert_eq!(commands.count("release-check"), 1);
    assert!(
        harness.dispatches().iter().all(|c| c.milestone.is_empty()),
        "no agent was dispatched for the milestone"
    );
    assert_eq!(harness.dispatches().len(), 2);
    let _ = fs::remove_dir_all(&repo);

    // A failing command fails the milestone check like a failing verifier would.
    let repo = init_workspace(
        "milestone-commands-red",
        &Cfg {
            states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        Some("m1"),
    );
    let state = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &FakeCommands::new(Box::new(|cmd, _| i32::from(cmd == "release-check"))),
    )
    .unwrap();
    assert!(state.milestones_completed.is_empty());
    assert_eq!(state.pending_milestone_replans.len(), 1);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_waiting_milestone_check_is_listed_on_the_usage_wait() {
    let repo = init_workspace(
        "wait-milestone",
        &Cfg {
            runner: "backoff_secs = []\nusage_probe_secs = [3600]",
            extra: "[roles.milestone_e2e]\nharness = \"claude\"\nmodel = \"big\"\n",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        Some("m1"),
    );
    let registry = FakeRegistry::default()
        .with(FakeHarness::always_advance("opencode"))
        .with(FakeHarness::new(
            "claude",
            Box::new(|_, _| failure(1, "", "429 Too Many Requests")),
        ));
    let pause = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let options = prism_core::RunnerOptions {
        max_parallel: 1,
        pause_flag: Some(pause.clone()),
        ..Default::default()
    };
    std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            prism_core::run_orchestrator_with_registry(
                &repo,
                &options,
                &registry,
                &FakeCommands::all_pass(),
            )
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "the wait never listed the milestone"
            );
            let listed = prism_core::load_run_state(&repo)
                .ok()
                .flatten()
                .is_some_and(|s| {
                    s.waiting_for_usage
                        .iter()
                        .any(|w| w.tickets.iter().any(|t| t == "milestone:m1"))
                });
            if listed {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        pause.store(true, Ordering::SeqCst);
        run.join().unwrap().unwrap();
    });
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn role_and_fallback_models_must_pass_the_models_policy() {
    let repo = init_workspace(
        "policy",
        &Cfg {
            extra: "[roles.implement]\nharness = \"claude\"\nmodel = \"forbidden\"\nfallback = { harness = \"pi\", model = \"fine\" }\n\n[[fallbacks]]\nharness = \"pi\"\nmodel = \"fine\"\nto = { harness = \"codex\", model = \"forbidden\" }\n",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let path = repo.join("prism.config.toml");
    let text = fs::read_to_string(&path).unwrap();
    PrismConfig::load_from_file(&path)
        .unwrap()
        .validate(&repo)
        .expect("no policy, no finding");
    fs::write(
        &path,
        text.replace("denied = []", "denied = [\"forbidden\"]"),
    )
    .unwrap();
    let errors = PrismConfig::load_from_file(&path)
        .unwrap()
        .validate(&repo)
        .unwrap_err();
    let named: Vec<String> = errors
        .iter()
        .filter_map(|e| match e {
            prism_core::ConfigValidationError::ModelNotPermitted { origin, model, .. }
                if model == "forbidden" =>
            {
                Some(origin.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(named.len(), 2, "{errors:?}");
    assert!(named.iter().any(|o| o == "[roles.implement]"));
    assert!(named.iter().any(|o| o.contains("`to`")));
    // An allowlist is enforced the same way.
    fs::write(&path, text.replace("allowed = []", "allowed = [\"fine\"]")).unwrap();
    let errors = PrismConfig::load_from_file(&path)
        .unwrap()
        .validate(&repo)
        .unwrap_err();
    assert!(errors
        .iter()
        .any(|e| e.to_string().contains("not in [models].allowed")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_human_gate_shows_its_description_to_the_approver() {
    let states = r#"
[[state_machines.implementation.states]]
id = "build"
role = "implement"
label = "Build"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "sign_off"
kind = "human_gate"
label = "Sign-off"
description = "Open the app and check that the totals match the invoice."
"#;
    let repo = init_workspace(
        "gate-description",
        &Cfg {
            states,
            ..Cfg::default()
        },
        "build",
        &[("T01", &[])],
        None,
    );
    run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &FakeCommands::all_pass(),
    )
    .unwrap();
    let board = read_board(&repo).unwrap();
    let ask = board
        .iter()
        .find(|e| e.meta_str("outcome") == Some("awaiting_approval"))
        .unwrap();
    assert!(ask
        .body
        .contains("Open the app and check that the totals match the invoice."));
    assert!(ask.body.contains("prism ticket approve T01"));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn the_endpoint_bridge_tells_local_models_what_the_workspace_files_say() {
    use prism_core::endpoint_bridge::{translate_request_to_prompt_tools_with, BridgeTexts};
    let repo = init_workspace(
        "bridge",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    fs::create_dir_all(repo.join(".prism/prompts/bridge")).unwrap();
    fs::write(
        prompt_file(&repo, "bridge/tool-protocol"),
        "[[S:protocol]]\n",
    )
    .unwrap();
    let texts = BridgeTexts::load(&repo);
    assert_eq!(texts.tool_protocol.trim(), "[[S:protocol]]");
    // The other file was missing: written from the factory default, then read from disk.
    assert!(prompt_file(&repo, "bridge/tool-call-repair").is_file());
    assert!(texts
        .tool_call_repair
        .contains("missing required JSON arguments"));

    let request = serde_json::json!({
        "model": "m",
        "messages": [{"role": "user", "content": "T01"}],
        "tools": [{"type": "function", "function": {"name": "shell", "description": "D1", "parameters": {"type": "object", "properties": {"command": {"type": "string"}}, "required": ["command"]}}}]
    });
    let (translated, _) = translate_request_to_prompt_tools_with(&request, "m", &texts);
    let system = translated["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("[[S:protocol]]"), "{system}");
    assert!(
        !system.contains("Tool Calling Protocol"),
        "no built-in text next to the file's"
    );
    let _ = fs::remove_dir_all(&repo);
}
