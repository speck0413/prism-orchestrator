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
    let args: Vec<String> = fs::read_to_string(args_file)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    // The owned call's system prompt spans several lines of the args file; keep one marker.
    match args.iter().position(|a| a == "--system-prompt") {
        Some(i) => {
            let end = i + args[i..]
                .iter()
                .position(|a| a == "--strict-mcp-config")
                .expect("owned flags follow the system prompt");
            let mut out = args[..=i].to_vec();
            out.push("<system prompt>".into());
            out.extend_from_slice(&args[end..]);
            out
        }
        None => args,
    }
}

fn allowed(args: &[String]) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == "--allowedTools")
        .map(|w| w[1].clone())
        .collect()
}

fn without_worktree_rules(rules: Vec<String>) -> Vec<String> {
    rules
        .into_iter()
        .filter(|r| !r.contains("git -C "))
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
        "git add",
        "git commit",
        "git restore",
        "git stash",
        "git merge",
        "git rebase",
        "mkdir",
        "touch",
        "cp",
        "mv",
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
    // The agent's own worktree, read-only through `git -C <exact path>`.
    for verb in ["status", "diff", "log", "show"] {
        expected.push("--allowedTools".into());
        expected.push(format!("Bash(git -C {} {verb}:*)", ws.display()));
    }
    expected.extend(
        [
            "--system-prompt",
            "<system prompt>",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--setting-sources",
            "",
            "--tools",
            "Bash,Read,Edit,Write,Grep",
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
    let rules = without_worktree_rules(allowed(&invoke_args(&ws, &args_file)));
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
    let rules = without_worktree_rules(allowed(&invoke_args(&ws2, &args_file2)));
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
            "--system-prompt",
            "<system prompt>",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--setting-sources",
            "",
            "--tools",
            "Bash,Read,Edit,Write,Grep"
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
            reviewers: Default::default(),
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

// ---------------------------------------------------------------------------------------------
// The project's own runnable artifacts, file setup and local git writes are on the default list.
// ---------------------------------------------------------------------------------------------

/// A Claude Code rule `Bash(<prefix>:*)` matches the command itself or the prefix and a space.
fn rules_match(entries: &[permissions::AllowEntry], command: &str) -> bool {
    entries
        .iter()
        .any(|e| command == e.command || command.starts_with(&format!("{} ", e.command)))
}

fn commands(ws: &Path) -> Vec<permissions::AllowEntry> {
    permissions::effective_for_workspace(ws).unwrap().entries
}

#[test]
fn a_rust_bin_crate_may_run_its_own_binary_set_up_files_and_commit_locally_but_never_push() {
    let (ws, _) = workspace("perm-rust-bin", "");
    fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"line-counter\"\nversion = \"0.1.0\"\n\n[lib]\nname = \"line_counter\"\n\n[[bin]]\nname = \"lc\"\npath = \"src/main.rs\"\n",
    )
    .unwrap();
    fs::create_dir_all(ws.join("src/bin")).unwrap();
    fs::write(ws.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(ws.join("src/bin/extra.rs"), "fn main() {}\n").unwrap();
    let entries = commands(&ws);
    let has = |c: &str| entries.iter().any(|e| e.command == c);
    for bin in ["line-counter", "lc", "extra"] {
        for dir in ["debug", "release"] {
            assert!(
                has(&format!("./target/{dir}/{bin}")),
                "./target/{dir}/{bin}"
            );
        }
    }
    assert!(has("target/debug/line-counter"));
    assert!(has("cargo run"));
    assert!(rules_match(
        &entries,
        "./target/debug/line-counter --bogus a"
    ));
    // Not another binary, and nothing the project does not define.
    assert!(!rules_match(&entries, "./target/debug/other"));
    for c in ["mkdir", "touch", "cp", "mv"] {
        assert!(has(c), "{c}");
        assert!(
            entries
                .iter()
                .any(|e| e.command == c && e.origin == "file setup inside the working folder"),
            "{c}"
        );
    }
    for c in [
        "git add",
        "git commit",
        "git restore",
        "git stash",
        "git merge",
        "git rebase",
    ] {
        assert!(has(c), "{c}");
    }
    assert!(rules_match(&entries, "git merge --no-edit master"));
    assert!(rules_match(&entries, "git rebase master"));
    assert!(!rules_match(&entries, "git mergetool"));
    assert!(rules_match(&entries, "git add src/a.rs tests/b.rs"));
    assert!(rules_match(&entries, "git commit -q -m \"x\""));
    for never in [
        "git push origin main",
        "git push",
        "git fetch",
        "git pull",
        "git remote add o /tmp/x",
        "git reset --hard HEAD",
        "git clean -fd",
        "git -C /tmp/x add a",
        "git checkout main",
    ] {
        assert!(!rules_match(&entries, never), "{never} must not match");
    }
    // The shown source of the new entries.
    let shown = permissions::describe(&permissions::effective_for_workspace(&ws).unwrap(), false);
    assert!(
        shown.contains("[git] git (local writes, never push)"),
        "{shown}"
    );
    assert!(
        shown.contains("[project] built binary of this Cargo package"),
        "{shown}"
    );
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn a_python_package_may_run_its_module_and_entry_script_and_a_node_package_its_bin() {
    let (ws, _) = workspace("perm-python", "");
    fs::write(
        ws.join("pyproject.toml"),
        "[project]\nname = \"line-counter\"\nversion = \"0.1.0\"\n\n[project.scripts]\nlc = \"line_counter.cli:main\"\n",
    )
    .unwrap();
    fs::create_dir_all(ws.join("line_counter")).unwrap();
    fs::write(ws.join("line_counter/__main__.py"), "").unwrap();
    fs::write(ws.join("main.py"), "").unwrap();
    fs::write(
        ws.join("package.json"),
        "{\"name\":\"x\",\"main\":\"./index.js\",\"bin\":{\"x\":\"bin/x.js\"},\"scripts\":{\"start\":\"node index.js\",\"test\":\"true\"}}",
    )
    .unwrap();
    let entries = commands(&ws);
    for want in [
        "python3 -m line_counter",
        "python -m line_counter",
        "python3 -m line_counter.cli",
        "python3 main.py",
        "node index.js",
        "node bin/x.js",
        "npm start",
        "mkdir",
        "git add",
        "git commit",
    ] {
        assert!(
            entries.iter().any(|e| e.command == want),
            "{want} missing from {:?}",
            entries.iter().map(|e| &e.command).collect::<Vec<_>>()
        );
    }
    assert!(rules_match(&entries, "python3 -m line_counter --help"));
    assert!(!rules_match(&entries, "python3 -m http.server"));
    assert!(!rules_match(&entries, "git push origin main"));
    // `approved_list` carries the same entries.
    permissions::set_mode(&ws, PermissionMode::ApprovedList).unwrap();
    let approved = commands(&ws);
    assert!(approved.iter().any(|e| e.command == "git add"));
    assert!(approved
        .iter()
        .any(|e| e.command == "python3 -m line_counter"));
    let _ = fs::remove_dir_all(&ws);
}

// ---------------------------------------------------------------------------------------------
// A milestone check refused commands: recorded, and one permission card when it explains the stop.
// ---------------------------------------------------------------------------------------------

const BINARY_REFUSAL: &str = "./target/debug/line-counter --bogus a; echo $?";

fn milestone_run(tag: &str, reason: &'static str) -> (PathBuf, prism_core::RunState) {
    let repo = permission_repo(tag, &[("A", &[])]);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
                return advance("ok");
            }
            blocked(reason)
        }),
    )
    .with_denials(Box::new(|inv, _| {
        if env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
            vec![]
        } else {
            vec![BINARY_REFUSAL.to_string(), "mkdir fixtures".to_string()]
        }
    }));
    let done =
        run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    (repo, done)
}

#[test]
fn a_milestone_blocked_by_a_refused_command_raises_a_permission_card_with_allowable_parts() {
    let (repo, done) = milestone_run(
        "perm-milestone",
        "Direct execution of ./target/debug/line-counter was denied with 'requires approval'",
    );
    assert_eq!(done.human_requests.len(), 1, "{:?}", done.human_requests);
    let (key, request) = done.human_requests.iter().next().unwrap();
    assert_eq!(
        key,
        "permission:./target/debug/line-counter ; mkdir fixtures"
    );
    assert_eq!(request.kind, "permission");
    assert_eq!(request.tickets, vec!["milestone:m1"]);
    assert!(done.needs_human.contains_key("milestone:m1"));
    let board = read_board(&repo).unwrap();
    let notes: Vec<_> = board
        .iter()
        .filter(|e| e.meta_str("outcome") == Some("permission_denials"))
        .collect();
    assert_eq!(notes.len(), 1, "refusals are recorded");
    assert!(notes[0].subject == "milestone:m1", "{}", notes[0].subject);
    let card = board
        .iter()
        .find(|e| e.meta_str("outcome") == Some("human_request"))
        .expect("a permission card")
        .body
        .clone();
    for needle in [
        "Needs you — permission",
        "`./target/debug/line-counter ; mkdir fixtures`",
        "prism permissions allow",
    ] {
        assert!(card.contains(needle), "card lacks {needle:?}:\n{card}");
    }
    // The generic milestone card is not raised alongside it.
    assert!(!board.iter().any(|e| e
        .body
        .contains("the milestone end-to-end agent reported blocked")));

    // Allowing the commands releases the milestone block.
    let (_, released) =
        permissions::allow_and_release(&repo, "./target/debug/line-counter ; mkdir fixtures")
            .unwrap();
    assert_eq!(released, 1);
    let state = prism_core::runner::load_run_state(&repo).unwrap().unwrap();
    assert!(
        state.human_requests.is_empty(),
        "{:?}",
        state.human_requests
    );
    assert!(!state.needs_human.contains_key("milestone:m1"));
    assert!(state.pending_milestone_replans.is_empty());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_milestone_block_with_its_own_reason_keeps_its_route_even_when_commands_were_refused() {
    let (repo, done) = milestone_run("perm-milestone-own", "the app window never opens");
    assert!(done.human_requests.is_empty(), "{:?}", done.human_requests);
    assert!(done.needs_human.contains_key("milestone:m1"));
    let notes = read_board(&repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("permission_denials"))
        .count();
    assert_eq!(notes, 1, "still recorded");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn claude_gets_the_scratch_folder_as_an_added_directory_and_not_as_an_allowlist_entry() {
    let (ws, args_file) = workspace("perm-scratch", "");
    // A scratch folder outside the working folder (a milestone check's checkout works elsewhere).
    let scratch = temp_dir("perm-scratch-outside").join("A");
    let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    let adapter = CliHarnessAdapter::from_prism_config(&cfg, "prism")
        .unwrap()
        .with_permissions(&cfg, Some(ws.clone()));
    use prism_core::HarnessAdapter;
    adapter
        .invoke(&HarnessInvocation {
            working_dir: ws.clone(),
            prompt: "do it".into(),
            model: Some("sonnet".into()),
            skill_file: None,
            env: vec![("PRISM_SCRATCH".into(), scratch.display().to_string())],
            resume_session: None,
        })
        .expect("fake claude runs");
    let args: Vec<String> = fs::read_to_string(&args_file)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let at = args
        .iter()
        .position(|a| a == "--add-dir")
        .expect("--add-dir");
    assert_eq!(args[at + 1], scratch.display().to_string());
    assert!(
        allowed(&args)
            .iter()
            .all(|r| !r.contains(&scratch.display().to_string())),
        "{args:?}"
    );
    // Without a scratch folder the flag is absent.
    let plain = invoke_args(&ws, &args_file);
    assert!(!plain.iter().any(|a| a == "--add-dir"));
    // A ticket's scratch folder lies inside its worktree and needs no flag either.
    adapter
        .invoke(&HarnessInvocation {
            working_dir: ws.clone(),
            prompt: "do it".into(),
            model: Some("sonnet".into()),
            skill_file: None,
            env: vec![(
                "PRISM_SCRATCH".into(),
                ws.join(".prism/tmp").display().to_string(),
            )],
            resume_session: None,
        })
        .expect("fake claude runs");
    let inside: Vec<String> = fs::read_to_string(&args_file)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert!(!inside.iter().any(|a| a == "--add-dir"), "{inside:?}");
    let _ = fs::remove_dir_all(&ws);
}

/// Argv of a dispatch in `phase` (`PRISM_EXECUTION_PHASE`), or of a plain one.
fn invoke_args_in_phase(ws: &Path, args_file: &Path, phase: Option<&str>) -> Vec<String> {
    let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    let adapter = CliHarnessAdapter::from_prism_config(&cfg, "prism")
        .unwrap()
        .with_permissions(&cfg, Some(ws.to_path_buf()));
    use prism_core::HarnessAdapter;
    adapter
        .invoke(&HarnessInvocation {
            working_dir: ws.to_path_buf(),
            prompt: "do it".into(),
            model: Some("sonnet".into()),
            skill_file: None,
            env: phase
                .map(|p| vec![("PRISM_EXECUTION_PHASE".to_string(), p.to_string())])
                .unwrap_or_default(),
            resume_session: None,
        })
        .expect("fake claude runs");
    fs::read_to_string(args_file)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn permission_mode_of(args: &[String]) -> String {
    let at = args.iter().position(|a| a == "--permission-mode").unwrap();
    args[at + 1].clone()
}

#[test]
fn reviewers_bypass_by_default_and_follow_the_agents_with_same_as_agents() {
    // Default: milestone checks and acceptance run with bypassPermissions and no allowlist;
    // implementers and QA keep the allowlist.
    let (ws, args_file) = workspace("perm-reviewers-default", "");
    for phase in ["milestone_vision_e2e", "acceptance"] {
        let args = invoke_args_in_phase(&ws, &args_file, Some(phase));
        assert_eq!(permission_mode_of(&args), "bypassPermissions", "{phase}");
        assert!(allowed(&args).is_empty(), "{phase}: {args:?}");
    }
    let agent = invoke_args_in_phase(&ws, &args_file, Some("slice_implementation"));
    assert_eq!(permission_mode_of(&agent), "acceptEdits");
    assert!(!allowed(&agent).is_empty());
    let _ = fs::remove_dir_all(&ws);

    // same_as_agents: reviewers get exactly what the agents get.
    let (ws, args_file) = workspace(
        "perm-reviewers-same",
        "[permissions]\nmode = \"project_commands\"\nreviewers = \"same_as_agents\"",
    );
    let agent = invoke_args_in_phase(&ws, &args_file, Some("slice_implementation"));
    for phase in ["milestone_vision_e2e", "acceptance"] {
        let args = invoke_args_in_phase(&ws, &args_file, Some(phase));
        assert_eq!(permission_mode_of(&args), "acceptEdits", "{phase}");
        assert_eq!(allowed(&args), allowed(&agent), "{phase}");
    }
    let _ = fs::remove_dir_all(&ws);

    // allow_everything mode is unchanged by either setting.
    for reviewers in ["allow_everything", "same_as_agents"] {
        let (ws, args_file) = workspace(
            &format!("perm-reviewers-all-{reviewers}"),
            &format!("[permissions]\nmode = \"allow_everything\"\nreviewers = \"{reviewers}\""),
        );
        for phase in [Some("slice_implementation"), Some("acceptance"), None] {
            let args = invoke_args_in_phase(&ws, &args_file, phase);
            assert_eq!(permission_mode_of(&args), "bypassPermissions");
            assert!(allowed(&args).is_empty());
        }
        let _ = fs::remove_dir_all(&ws);
    }
}

#[test]
fn prism_permissions_shows_and_sets_the_reviewers_choice() {
    let (ws, _) = workspace("perm-reviewers-cli", "");
    let shown = cli(&ws, &["permissions", "show"]).unwrap();
    assert!(
        shown.contains("Reviewers (milestone and release checks): allow_everything"),
        "{shown}"
    );
    assert!(
        shown.contains("prism permissions reviewers <allow_everything|same_as_agents>"),
        "{shown}"
    );
    let out = cli(&ws, &["permissions", "reviewers", "same_as_agents"]).unwrap();
    assert!(out.contains("same_as_agents"), "{out}");
    assert!(!out.contains(ALLOW_EVERYTHING_WARNING), "{out}");
    let shown = cli(&ws, &["permissions", "show"]).unwrap();
    assert!(
        shown.contains("Reviewers (milestone and release checks): same_as_agents"),
        "{shown}"
    );
    let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    assert_eq!(
        cfg.permissions_config().reviewers,
        permissions::ReviewerPermissions::SameAsAgents
    );
    // The mode and the user's list are kept.
    assert_eq!(
        cfg.permissions_config().mode,
        PermissionMode::ProjectCommands
    );
    let out = cli(&ws, &["permissions", "reviewers", "allow_everything"]).unwrap();
    assert!(out.contains(ALLOW_EVERYTHING_WARNING), "{out}");
    let err = cli(&ws, &["permissions", "reviewers", "nobody"]).unwrap_err();
    assert!(
        err.contains("reviewers <allow_everything|same_as_agents>"),
        "{err}"
    );
    let _ = fs::remove_dir_all(&ws);
}
