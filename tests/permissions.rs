//! What agents may run: the `[permissions]` modes, the exact arguments each mode gives Claude
//! Code, the allowlist built from a project's own configuration, the one-card stop for a refused
//! command, and `prism permissions`. Fakes only: a shell script stands in for `claude`.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::permissions::{
    self, AllowSource, PermissionMode, PermissionsConfig, ALLOW_EVERYTHING_WARNING,
};
use prism_core::{
    read_board, resolve_ticket_escalation, run_orchestrator, CliHarnessAdapter, HarnessInvocation,
    HarnessKind, PrismConfig, TicketStatus,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const QA_COMMANDS: &str = "label = \"QA\"\nrequired_commands = [\"cargo test --quiet\", \"cargo fmt --all -- --check\", \"cd app && npm run test:e2e -- --workers 2\"]";

fn states() -> String {
    E2E_ONLY_STATES.replace("label = \"QA\"", QA_COMMANDS)
}

/// A workspace whose plan names a setup command and whose config names gate, smoke and user
/// commands; the harness is a fake `claude` that records its arguments.
fn workspace(tag: &str, permissions: &str) -> (PathBuf, PathBuf) {
    let ws = temp_dir(tag);
    let args = ws.join("args.txt");
    let claude = ws.join("claude");
    write_script(
        &claude,
        &format!(
            "#!/usr/bin/env sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}'\ncat > /dev/null\nprintf '%s\\n' '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"{{\\\"signal\\\": \\\"advance\\\", \\\"summary\\\": \\\"ok\\\"}}\",\"permission_denials\":[],\"usage\":{{\"input_tokens\":1,\"output_tokens\":1}}}}'\n",
            args.display()
        ),
    );
    let harness = format!(
        "active = \"claude\"\nbinary_path = \"{}\"",
        claude.display()
    );
    let states = states();
    let mut text = config_text(&Cfg {
        harness: &harness,
        runner: "app_smoke = \"xvfb-run ./scripts/smoke.sh {screenshot}\"",
        extra: permissions,
        states: &states,
    });
    text = text.replace(
        "stable_tag_prefix = \"prism-stable-\"",
        "stable_tag_prefix = \"prism-stable-\"\nmerge_gate_commands = [\"cargo clippy --all-targets -- -D warnings\"]",
    );
    fs::write(ws.join("prism.config.toml"), text).unwrap();
    write_dag(&ws, "implement", &[("A", &[])], Some("m1"));
    // The plan's setup command.
    let dag_path = ws.join(".prism/tickets-dag.json");
    let mut dag: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&dag_path).unwrap()).unwrap();
    dag["setup_commands"] = serde_json::json!(["npm ci"]);
    fs::write(&dag_path, serde_json::to_string_pretty(&dag).unwrap()).unwrap();
    (ws, args)
}

fn invoke_args(ws: &Path, args_file: &Path) -> Vec<String> {
    let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    let adapter = CliHarnessAdapter::from_prism_config(&cfg, "prism")
        .unwrap()
        .with_permissions(&cfg, Some(ws.to_path_buf()));
    assert_eq!(adapter.kind, HarnessKind::Claude);
    use prism_core::HarnessAdapter;
    adapter
        .invoke(&HarnessInvocation {
            working_dir: ws.to_path_buf(),
            prompt: "do it".into(),
            model: Some("sonnet".into()),
            skill_file: None,
            env: vec![],
            resume_session: None,
        })
        .expect("fake claude runs");
    fs::read_to_string(args_file)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn allowed(args: &[String]) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == "--allowedTools")
        .map(|w| w[1].clone())
        .collect()
}

#[test]
fn project_commands_is_the_default_and_passes_the_projects_commands_as_allowed_tools() {
    let (ws, args_file) = workspace("perm-default", "");
    let args = invoke_args(&ws, &args_file);
    let mut expected: Vec<String> = [
        "-p",
        "--model",
        "sonnet",
        "--output-format",
        "json",
        "--permission-mode",
        "acceptEdits",
    ]
    .map(String::from)
    .to_vec();
    let rules = [
        "npm ci",
        "cargo test",
        "cargo fmt",
        "npm run test:e2e",
        "cargo clippy",
        "xvfb-run",
        "git status",
        "git diff",
        "git log",
        "git show",
        "git branch",
        "git rev-parse",
        "git ls-files",
        "git blame",
        "git describe",
        "tail",
        "head",
        "grep",
        "wc",
        "cat",
        "ls",
        "echo",
        "sort",
        "uniq",
        "cut",
        "pwd",
        "which",
        "true",
        "test",
        "cargo build",
        "cargo check",
        "cargo run",
        "npm install",
        "npm test",
        "npm run",
        "npx playwright",
        "npx tsc",
    ];
    for r in rules {
        expected.push("--allowedTools".into());
        expected.push(format!("Bash({r}:*)"));
    }
    expected.extend(
        [
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--setting-sources",
            "project",
            "--tools",
            "Bash,Edit,Read,Write,Glob,Grep",
        ]
        .map(String::from),
    );
    assert_eq!(args, expected);
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn approved_list_adds_the_users_commands_and_project_commands_mode_merges_them_too() {
    let section = "[permissions]\nmode = \"approved_list\"\nallowed_commands = [\"make lint\", \"docker compose up:*\"]\n";
    let (ws, args_file) = workspace("perm-approved", section);
    let rules = allowed(&invoke_args(&ws, &args_file));
    assert!(
        rules.contains(&"Bash(cargo test:*)".to_string()),
        "{rules:?}"
    );
    assert_eq!(
        &rules[rules.len() - 2..],
        ["Bash(make lint:*)", "Bash(docker compose up:*)"],
        "the user's commands come last, a trailing `:*` is normalised"
    );

    // The same list in project_commands mode is merged as well.
    let section =
        "[permissions]\nmode = \"project_commands\"\nallowed_commands = [\"make lint\"]\n";
    let (ws2, args_file2) = workspace("perm-merged", section);
    let rules = allowed(&invoke_args(&ws2, &args_file2));
    assert_eq!(rules.last().unwrap(), "Bash(make lint:*)");
    for d in [ws, ws2] {
        let _ = fs::remove_dir_all(d);
    }
}

#[test]
fn allow_everything_is_bypass_permissions_without_an_allowlist() {
    let (ws, args_file) = workspace(
        "perm-everything",
        "[permissions]\nmode = \"allow_everything\"\n",
    );
    let args = invoke_args(&ws, &args_file);
    assert_eq!(
        args,
        [
            "-p",
            "--model",
            "sonnet",
            "--output-format",
            "json",
            "--permission-mode",
            "bypassPermissions",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--setting-sources",
            "project",
            "--tools",
            "Bash,Edit,Read,Write,Glob,Grep"
        ]
    );
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn a_legacy_bypass_setting_still_means_allow_everything_and_a_hand_set_mode_passes_through() {
    let (ws, args_file) = workspace("perm-legacy", "");
    let text = fs::read_to_string(ws.join("prism.config.toml")).unwrap();
    fs::write(
        ws.join("prism.config.toml"),
        text.replace(
            "active = \"claude\"",
            "active = \"claude\"\nclaude_permission_mode = \"bypassPermissions\"",
        ),
    )
    .unwrap();
    let args = invoke_args(&ws, &args_file);
    assert!(args
        .windows(2)
        .any(|w| w == ["--permission-mode", "bypassPermissions"]));
    assert!(allowed(&args).is_empty());

    let text = fs::read_to_string(ws.join("prism.config.toml")).unwrap();
    fs::write(
        ws.join("prism.config.toml"),
        text.replace("bypassPermissions", "plan"),
    )
    .unwrap();
    let args = invoke_args(&ws, &args_file);
    assert!(args.windows(2).any(|w| w == ["--permission-mode", "plan"]));
    assert!(allowed(&args).is_empty());
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn a_command_allowed_while_a_run_is_going_applies_to_the_next_dispatch() {
    let (ws, args_file) = workspace("perm-live", "");
    let adapter_cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    let adapter = CliHarnessAdapter::from_prism_config(&adapter_cfg, "prism")
        .unwrap()
        .with_permissions(&adapter_cfg, Some(ws.clone()));
    assert!(!allowed(&invoke_args(&ws, &args_file)).contains(&"Bash(make lint:*)".to_string()));
    permissions::allow_command(&ws, "make lint").unwrap();
    let (_, entries) = adapter.claude_permission_args();
    assert!(entries.iter().any(|e| e.command == "make lint"));
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn the_allowlist_from_a_fixture_config_says_where_each_entry_came_from() {
    let section = "[permissions]\nmode = \"approved_list\"\nallowed_commands = [\"make lint\"]\n";
    let (ws, _) = workspace("perm-sources", section);
    let eff = permissions::effective_for_workspace(&ws).unwrap();
    assert_eq!(eff.mode, PermissionMode::ApprovedList);
    let find = |c: &str| {
        eff.entries
            .iter()
            .find(|e| e.command == c)
            .unwrap_or_else(|| panic!("{c} missing: {:?}", eff.entries))
    };
    assert_eq!(find("npm ci").source, AllowSource::Project);
    assert_eq!(find("npm ci").origin, "setup command");
    assert_eq!(
        find("cargo test").origin,
        "required command of state perform_qa"
    );
    assert_eq!(find("npm run test:e2e").source, AllowSource::Project);
    assert_eq!(find("cargo clippy").origin, "merge gate command");
    assert_eq!(find("xvfb-run").origin, "app smoke command");
    assert_eq!(find("git status").source, AllowSource::Git);
    assert_eq!(find("cargo build").source, AllowSource::Toolchain);
    assert_eq!(find("make lint").source, AllowSource::User);
    // No duplicates.
    let mut names: Vec<_> = eff.entries.iter().map(|e| e.command.clone()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), eff.entries.len());
    // allow_everything: no list.
    permissions::set_mode(&ws, PermissionMode::AllowEverything).unwrap();
    let eff = permissions::effective_for_workspace(&ws).unwrap();
    assert!(eff.entries.is_empty());
    assert!(permissions::describe(&eff, true).contains(ALLOW_EVERYTHING_WARNING));
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn other_harnesses_say_what_the_mode_maps_to() {
    let m = PermissionMode::ProjectCommands;
    assert!(permissions::harness_support_note("codex", m).contains("--sandbox workspace-write"));
    assert!(
        permissions::harness_support_note("codex", PermissionMode::AllowEverything)
            .contains("--dangerously-bypass-approvals-and-sandbox")
    );
    assert!(permissions::harness_support_note("opencode", m).contains("--auto"));
    assert!(permissions::harness_support_note("pi", m).contains("no permission system"));
    assert!(permissions::harness_support_note("claude", m).contains("--allowedTools"));
}

#[test]
fn codex_gets_a_workspace_write_sandbox_or_the_bypass_flag() {
    let (ws, _) = workspace("perm-codex", "");
    let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    let adapter = CliHarnessAdapter::new(HarnessKind::Codex, None, "prism")
        .with_permissions(&cfg, Some(ws.clone()));
    use prism_core::HarnessAdapter;
    let inv = HarnessInvocation {
        working_dir: ws.clone(),
        prompt: "p".into(),
        model: None,
        skill_file: None,
        env: vec![],
        resume_session: None,
    };
    let mut spec = adapter.build_command(&inv);
    adapter.apply_codex_permissions(&mut spec);
    assert_eq!(&spec.args[..3], ["exec", "--sandbox", "workspace-write"]);
    permissions::set_mode(&ws, PermissionMode::AllowEverything).unwrap();
    let mut spec = adapter.build_command(&inv);
    adapter.apply_codex_permissions(&mut spec);
    assert_eq!(
        &spec.args[..2],
        ["exec", "--dangerously-bypass-approvals-and-sandbox"]
    );
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn claude_permission_denials_are_parsed_from_the_envelope_and_do_not_stop_the_dispatch() {
    let ws = temp_dir("perm-denial");
    let claude = ws.join("claude");
    write_script(
        &claude,
        "#!/usr/bin/env sh\ncat > /dev/null\nprintf '%s\\n' '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"{\\\"signal\\\": \\\"advance\\\", \\\"summary\\\": \\\"ok\\\"}\",\"permission_denials\":[{\"tool_name\":\"Bash\",\"tool_use_id\":\"t1\",\"tool_input\":{\"command\":\"cargo test --quiet\",\"description\":\"run\"}},{\"tool_name\":\"Read\",\"tool_use_id\":\"t2\",\"tool_input\":{\"file_path\":\"/main/Cargo.toml\"}}],\"usage\":{\"input_tokens\":7,\"output_tokens\":3}}'\n",
    );
    let adapter = CliHarnessAdapter::new(HarnessKind::Claude, Some(claude), "prism");
    use prism_core::HarnessAdapter;
    let out = adapter
        .invoke(&HarnessInvocation {
            working_dir: ws.clone(),
            prompt: "x".into(),
            model: None,
            skill_file: None,
            env: vec![],
            resume_session: None,
        })
        .unwrap();
    let commands: Vec<&str> = out
        .permission_denials
        .iter()
        .map(|d| d.command.as_str())
        .collect();
    assert_eq!(commands, ["cargo test --quiet", "Read /main/Cargo.toml"]);
    assert_eq!(out.usage.unwrap().input_tokens, 7);
    assert_eq!(out.signal.kind(), "advance");
    let _ = fs::remove_dir_all(&ws);
}

const COMPOUND: &str = "python -m unittest discover -s tests 2>&1 | tail -n 40; echo \"exit=${PIPESTATUS[0]}\"; git status --short";
const OUTSIDE_READ: &str = "Read /home/me/line-counter/Cargo.toml";

fn permission_repo(tag: &str, tickets: &[(&str, &[&str])]) -> PathBuf {
    init_workspace(
        tag,
        &Cfg {
            runner: "max_replans_per_subject = 3",
            states: E2E_ONLY_STATES,
            ..Cfg::default()
        },
        "implement",
        tickets,
        Some("m1"),
    )
}

fn blocked(reason: &str) -> Reply {
    Ok(prism_core::AgentSignal::Blocked {
        reason: reason.into(),
        notes: None,
        kind: None,
    })
}

/// The two shapes from real runs: a compound command whose head is allowed, and a Read outside
/// the worktree. The agent adapts and advances, so there is no card: the refusals are only noted.
#[test]
fn a_refusal_the_agent_works_around_raises_no_card_and_is_noted() {
    let repo = permission_repo("perm-adapts", &[("A", &[]), ("B", &[])]);
    let seen = std::sync::Mutex::new(std::collections::HashSet::new());
    let harness = FakeHarness::new("opencode", Box::new(|_, _| advance("ok"))).with_denials(
        Box::new(move |inv, _| {
            let ticket = env_val(inv, "PRISM_TICKET_ID");
            if ticket.is_empty() || !seen.lock().unwrap().insert(ticket.clone()) {
                return vec![];
            }
            match ticket.as_str() {
                "A" => vec![COMPOUND.to_string()],
                _ => vec![OUTSIDE_READ.to_string()],
            }
        }),
    );
    let done =
        run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    assert!(done.human_requests.is_empty(), "{:?}", done.human_requests);
    for id in ["A", "B"] {
        assert_ne!(done.tickets[id].status, TicketStatus::AwaitingHuman, "{id}");
        assert_ne!(done.tickets[id].status, TicketStatus::Blocked, "{id}");
    }
    let notes: Vec<String> = read_board(&repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("permission_denials"))
        .map(|e| e.body)
        .collect();
    assert!(!notes.is_empty());
    assert!(
        notes.iter().any(|n| n.contains("git status --short")),
        "{notes:?}"
    );
    assert!(notes.iter().any(|n| n.contains(OUTSIDE_READ)), "{notes:?}");
    let _ = fs::remove_dir_all(&repo);
}

/// A step that ends blocked after refusals: ONE card names every refused command, it is not an
/// environment problem and the planner is not asked.
#[test]
fn a_step_that_ends_blocked_after_refusals_raises_one_card_listing_them() {
    let repo = permission_repo("perm-card", &[("A", &[]), ("B", &[])]);
    let planner_passes = Arc::new(AtomicUsize::new(0));
    let planner_passes_c = Arc::clone(&planner_passes);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                planner_passes_c.fetch_add(1, Ordering::SeqCst);
            }
            if matches!(env_val(inv, "PRISM_TICKET_ID").as_str(), "A" | "B")
                && env_val(inv, "PRISM_STATE_ID") == "implement"
            {
                return blocked("could not run cargo test");
            }
            advance("ok")
        }),
    )
    .with_denials(Box::new(|_, _| {
        vec!["cargo test --quiet".to_string(), "make lint".to_string()]
    }));
    let done =
        run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    assert_eq!(planner_passes.load(Ordering::SeqCst), 0, "no planner pass");
    for id in ["A", "B"] {
        assert_eq!(done.tickets[id].status, TicketStatus::AwaitingHuman, "{id}");
    }
    assert_eq!(done.human_requests.len(), 1);
    let (key, request) = done.human_requests.iter().next().unwrap();
    assert_eq!(key, "permission:cargo test --quiet ; make lint");
    assert_eq!(request.kind, "permission");
    assert_eq!(request.tickets, vec!["A", "B"]);
    let cards: Vec<_> = read_board(&repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("human_request"))
        .collect();
    assert_eq!(cards.len(), 1, "one card, however many tickets");
    let card = &cards[0].body;
    for needle in [
        "Needs you — permission",
        "`cargo test --quiet ; make lint`",
        "prism permissions allow",
        "(recommended)",
    ] {
        assert!(card.contains(needle), "card lacks {needle:?}:\n{card}");
    }
    assert!(
        !card.contains("environment"),
        "not an environment problem:\n{card}"
    );

    // Answering with option 1 allows every listed command and releases both tickets.
    resolve_ticket_escalation(&repo, "A", "1 allow it", None, None).unwrap();
    let config = fs::read_to_string(repo.join("prism.config.toml")).unwrap();
    assert!(config.contains("[permissions]"), "{config}");
    assert!(config.contains("\"cargo test\""), "{config}");
    assert!(config.contains("\"make lint\""), "{config}");
    let state = prism_core::runner::load_run_state(&repo).unwrap().unwrap();
    assert!(state.human_requests.is_empty());
    for id in ["A", "B"] {
        assert_eq!(state.tickets[id].status, TicketStatus::Queued, "{id}");
    }
    let _ = fs::remove_dir_all(&repo);
}

const LINE_COUNTER_REFUSAL: &str =
    "git -C /home/me/wt/T01 status --short; git -C /home/me/wt/T01 ls-files";

/// The Line Counter shape: the agent escalates because its criteria contradict each other, and in
/// the same step a compound `git -C` command was refused. The escalation keeps its own route (a
/// planner pass); the refusal is only a note, there is no permission card.
#[test]
fn an_escalation_with_an_unrelated_refusal_goes_to_the_planner_without_a_permission_card() {
    let repo = permission_repo("perm-escalate", &[("A", &[])]);
    let planner_passes = Arc::new(AtomicUsize::new(0));
    let planner_passes_c = Arc::clone(&planner_passes);
    let escalated = Arc::new(AtomicUsize::new(0));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                planner_passes_c.fetch_add(1, Ordering::SeqCst);
                return advance("ok");
            }
            if env_val(inv, "PRISM_TICKET_ID") == "A" && escalated.fetch_add(1, Ordering::SeqCst) == 0
            {
                return Ok(prism_core::AgentSignal::EscalateToPlanning {
                    target_planning_state: "spec_prd".into(),
                    reason: "criterion 1 says one global column width but the example shows a width per column".into(),
                    notes: None,
                });
            }
            advance("ok")
        }),
    )
    .with_denials(Box::new(|_, _| vec![LINE_COUNTER_REFUSAL.to_string()]));
    let done =
        run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    assert!(
        planner_passes.load(Ordering::SeqCst) >= 1,
        "the planner got the escalation"
    );
    assert!(
        done.human_requests
            .keys()
            .all(|k| !k.starts_with("permission:")),
        "{:?}",
        done.human_requests
    );
    let notes: Vec<String> = read_board(&repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("permission_denials"))
        .map(|e| e.body)
        .collect();
    assert!(
        notes.iter().any(|n| n.contains("git -C")),
        "the refusals stay a note: {notes:?}"
    );
    let _ = fs::remove_dir_all(&repo);
}

/// A blocked step that states no reason of its own is explained by the refusals (a card), and the
/// card offers the allowlistable parts of a compound refusal, never the whole string.
#[test]
fn a_card_for_a_compound_refusal_offers_its_parts_and_skips_git_dash_c() {
    let repo = permission_repo("perm-compound", &[("A", &[])]);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|_, _| blocked("")),
    )
    .with_denials(Box::new(|_, _| {
        vec![format!(
            "{LINE_COUNTER_REFUSAL}; cargo test --quiet 2>&1 | tail -n 5; echo \"x=${{PIPESTATUS[0]}}\""
        )]
    }));
    let done =
        run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    let (key, request) = done.human_requests.iter().next().expect("one card");
    assert_eq!(key, "permission:cargo test", "only the allowlistable part");
    assert_eq!(request.kind, "permission");
    let card = read_board(&repo)
        .unwrap()
        .into_iter()
        .find(|e| e.meta_str("outcome") == Some("human_request"))
        .unwrap()
        .body;
    assert!(card.contains("Not offered for the allowlist"), "{card}");
    assert!(card.contains("git -C"), "{card}");
    resolve_ticket_escalation(&repo, "A", "1 allow", None, None).unwrap();
    let config = fs::read_to_string(repo.join("prism.config.toml")).unwrap();
    assert!(config.contains("\"cargo test\""), "{config}");
    assert!(!config.contains("git -C"), "{config}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn refusal_parts_never_offer_git_dash_c_expansions_or_a_bare_git() {
    let parts = permissions::refusal_parts(&[
        "git -C /x status --short; git -C /x ls-files".to_string(),
        "python3 -m unittest discover -s tests 2>&1 | tail -n 40; echo \"e=${PIPESTATUS[0]}\""
            .to_string(),
        "Read /home/me/x".to_string(),
        "npm run build".to_string(),
    ]);
    assert_eq!(
        parts.allowable,
        vec!["python3 -m unittest", "npm run build"]
    );
    assert_eq!(parts.skipped.len(), 3, "{:?}", parts.skipped);
    assert!(parts.skipped_note().contains("git -C"));
    assert!(
        permissions::allow_refused_command(Path::new("/nonexistent"), "git -C /x status").is_err()
    );
}

/// The same command refused in two dispatches in a row means the agent cannot work around it.
#[test]
fn the_same_command_refused_in_two_consecutive_dispatches_raises_a_card() {
    let repo = permission_repo("perm-repeat", &[("A", &[])]);
    let harness = FakeHarness::new("opencode", Box::new(|_, _| advance("ok")))
        .with_denials(Box::new(|_, _| vec!["make lint".to_string()]));
    let done =
        run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    assert_eq!(done.tickets["A"].status, TicketStatus::AwaitingHuman);
    assert_eq!(
        harness.states_for("A").len(),
        2,
        "the second dispatch raised it"
    );
    let (key, request) = done.human_requests.iter().next().unwrap();
    assert_eq!(key, "permission:make lint");
    assert_eq!(request.kind, "permission");
    let _ = fs::remove_dir_all(&repo);

    // Different commands in consecutive dispatches are not a repeat.
    let repo = permission_repo("perm-varied", &[("A", &[])]);
    let harness = FakeHarness::new("opencode", Box::new(|_, _| advance("ok")))
        .with_denials(Box::new(|_, index| vec![format!("make step{index}")]));
    let done =
        run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    assert!(done.human_requests.is_empty(), "{:?}", done.human_requests);
    let _ = fs::remove_dir_all(&repo);
}

fn cli(ws: &Path, args: &[&str]) -> Result<String, String> {
    run_cli(args.iter().copied(), ws).map_err(|e| e.to_string())
}

#[test]
fn prism_permissions_shows_allows_removes_and_sets_the_mode() {
    let (ws, _) = workspace("perm-cli", "");
    let shown = cli(&ws, &["permissions", "show"]).unwrap();
    assert!(
        shown.contains("Permission mode: project_commands"),
        "{shown}"
    );
    assert!(shown.contains("cargo test"), "{shown}");
    assert!(
        shown.contains("[project] required command of state perform_qa"),
        "{shown}"
    );
    assert!(shown.contains("[git] git (read-only)"), "{shown}");
    assert!(shown.contains("[toolchain]"), "{shown}");

    let out = cli(&ws, &["permissions", "allow", "make", "lint"]).unwrap();
    assert!(out.contains("`make lint`"), "{out}");
    let shown = cli(&ws, &["permissions", "show"]).unwrap();
    assert!(
        shown.contains("make lint") && shown.contains("[you] added by you"),
        "{shown}"
    );

    let out = cli(&ws, &["permissions", "remove", "make lint"]).unwrap();
    assert!(out.contains("Removed"), "{out}");
    let out = cli(&ws, &["permissions", "remove", "make lint"]).unwrap();
    assert!(out.contains("is not in your allowed commands"), "{out}");

    let out = cli(&ws, &["permissions", "mode", "allow_everything"]).unwrap();
    assert!(out.contains(ALLOW_EVERYTHING_WARNING), "{out}");
    let shown = cli(&ws, &["permissions", "show"]).unwrap();
    assert!(
        shown.contains("Permission mode: allow_everything"),
        "{shown}"
    );
    assert!(shown.contains(ALLOW_EVERYTHING_WARNING), "{shown}");
    let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    assert_eq!(
        cfg.permissions,
        Some(PermissionsConfig {
            mode: PermissionMode::AllowEverything,
            allowed_commands: vec![]
        })
    );
    let err = cli(&ws, &["permissions", "mode", "yolo"]).unwrap_err();
    assert!(
        err.contains("project_commands|approved_list|allow_everything"),
        "{err}"
    );

    // `prism doctor` says what the mode does for the harness.
    let doctor = cli(&ws, &["doctor"]).unwrap();
    assert!(
        doctor.contains("What agents may run: allow_everything"),
        "{doctor}"
    );
    assert!(doctor.contains("bypassPermissions"), "{doctor}");
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn the_default_wait_for_a_person_is_four_hours() {
    assert_eq!(prism_core::config::DEFAULT_MAX_HUMAN_WAIT_SECS, 4 * 3600);
    assert_eq!(prism_core::runner::format_wait_secs(4 * 3600), "4h");
    assert_eq!(prism_core::runner::format_wait_secs(90), "2m");
}
