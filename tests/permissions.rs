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
use prism_core::PermissionDeniedInfo;
use prism_core::{
    read_board, resolve_ticket_escalation, run_orchestrator, CliHarnessAdapter, HarnessError,
    HarnessInvocation, HarnessKind, PrismConfig, TicketStatus,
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
fn claude_permission_denials_are_parsed_from_the_envelope_and_stop_the_dispatch() {
    let ws = temp_dir("perm-denial");
    let claude = ws.join("claude");
    write_script(
        &claude,
        "#!/usr/bin/env sh\ncat > /dev/null\nprintf '%s\\n' '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"I could not run it.\",\"permission_denials\":[{\"tool_name\":\"Bash\",\"tool_use_id\":\"t1\",\"tool_input\":{\"command\":\"cargo test --quiet\",\"description\":\"run\"}},{\"tool_name\":\"Bash\",\"tool_use_id\":\"t2\",\"tool_input\":{\"command\":\"python -m unittest\"}}],\"usage\":{\"input_tokens\":7,\"output_tokens\":3}}'\n",
    );
    let adapter = CliHarnessAdapter::new(HarnessKind::Claude, Some(claude), "prism");
    use prism_core::HarnessAdapter;
    let err = adapter
        .invoke(&HarnessInvocation {
            working_dir: ws.clone(),
            prompt: "x".into(),
            model: None,
            skill_file: None,
            env: vec![],
            resume_session: None,
        })
        .unwrap_err();
    match err {
        HarnessError::PermissionDenied(denied) => {
            assert_eq!(denied.command, "cargo test --quiet");
            assert_eq!(
                denied.commands,
                ["cargo test --quiet", "python -m unittest"]
            );
            assert_eq!(denied.usage.unwrap().input_tokens, 7);
        }
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
    let _ = fs::remove_dir_all(&ws);
}

/// A refused command stops the ticket with ONE card that names it; it is not an environment
/// problem and the planner is not asked.
#[test]
fn a_refused_command_stops_the_ticket_with_one_card_and_no_planner_pass() {
    let repo = init_workspace(
        "perm-card",
        &Cfg {
            runner: "max_replans_per_subject = 3",
            states: E2E_ONLY_STATES,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[])],
        Some("m1"),
    );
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
                return Err(HarnessError::PermissionDenied(Box::new(
                    PermissionDeniedInfo {
                        binary: "claude".into(),
                        command: "cargo test --quiet".into(),
                        commands: vec!["cargo test --quiet".into()],
                        usage: None,
                    },
                )));
            }
            advance("ok")
        }),
    );
    let done =
        run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    assert_eq!(planner_passes.load(Ordering::SeqCst), 0, "no planner pass");
    for id in ["A", "B"] {
        assert_eq!(done.tickets[id].status, TicketStatus::AwaitingHuman, "{id}");
    }
    // One request for the command, both tickets on it.
    assert_eq!(done.human_requests.len(), 1);
    let (key, request) = done.human_requests.iter().next().unwrap();
    assert_eq!(key, "permission:cargo test --quiet");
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
        "Refused command: `cargo test --quiet`",
        "Allow `cargo test --quiet` for agents from now on, with any arguments",
        "allow_everything",
        "prism permissions allow 'cargo test --quiet'",
        "(recommended)",
    ] {
        assert!(card.contains(needle), "card lacks {needle:?}:\n{card}");
    }
    assert!(
        !card.contains("environment"),
        "not an environment problem:\n{card}"
    );

    // Answering with option 1 allows the command and releases both tickets.
    resolve_ticket_escalation(&repo, "A", "1 allow it", None, None).unwrap();
    let config = fs::read_to_string(repo.join("prism.config.toml")).unwrap();
    assert!(config.contains("[permissions]"), "{config}");
    assert!(config.contains("\"cargo test\""), "{config}");
    let state = prism_core::runner::load_run_state(&repo).unwrap().unwrap();
    assert!(state.human_requests.is_empty());
    for id in ["A", "B"] {
        assert_eq!(state.tickets[id].status, TicketStatus::Queued, "{id}");
    }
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
