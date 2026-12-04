//! Phase 4, part 1: roles name a harness plus a model; one-to-one fallbacks; usage limits make
//! work wait instead of blocking. Every harness here is a fake (in-process, or a shell script that
//! prints the verified error texts); nothing spends tokens or touches the network.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::{
    choose_agent, detect_usage_limit, load_run_state, parse_resume_time, read_board,
    resolve_state_agent, run_orchestrator, run_orchestrator_with_registry, AgentChoice, AgentPair,
    BoardKind, CliHarnessAdapter, CliHarnessRegistry, ConfigValidationError, HarnessAdapter,
    HarnessError, HarnessInvocation, HarnessKind, LimitCapture, PrismConfig, RunStatus,
    SessionSupport, TicketDag, TicketStatus, LIMIT_CAPTURES_REL_DIR,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ROLES_CLAUDE_IMPLEMENT: &str = r#"
[roles.implement]
harness = "claude"
model = "m1"
"#;

fn is_implement(inv: &prism_core::HarnessInvocation) -> bool {
    env_val(inv, "PRISM_STATE_ID") == "implement"
}

fn is_probe(inv: &prism_core::HarnessInvocation) -> bool {
    matches!(
        env_val(inv, "PRISM_EXECUTION_PHASE").as_str(),
        "usage_probe" | "limit_cross_check"
    )
}

fn captures(repo: &Path) -> Vec<LimitCapture> {
    let dir = repo.join(LIMIT_CAPTURES_REL_DIR);
    let mut paths: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    paths.sort();
    paths
        .into_iter()
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            name.ends_with(".json") && !name.ends_with(".cross-check.json")
        })
        .map(|p| serde_json::from_str(&fs::read_to_string(&p).unwrap()).expect("capture JSON"))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// 1 + 2. Roles and multi-harness runs
// ---------------------------------------------------------------------------------------------

/// A fake harness binary: logs who ran what, then prints an advance signal.
#[cfg(unix)]
fn write_fake_binary(dir: &Path, name: &str, log: &Path) -> PathBuf {
    let path = dir.join(name);
    write_script(
        &path,
        &format!(
            "#!/usr/bin/env sh\nmodel=''\nprev=''\nfor a in \"$@\"; do [ \"$prev\" = '--model' ] && model=\"$a\"; prev=\"$a\"; done\necho \"{name} ${{PRISM_TICKET_ID:-$PRISM_MILESTONE_ID}} ${{PRISM_STATE_ID:-milestone}} $model\" >> '{}'\necho '{{\"signal\":\"advance\",\"summary\":\"{name} finished\"}}'\n",
            log.display()
        ),
    );
    path
}

#[cfg(unix)]
#[test]
fn role_table_routes_implement_and_qa_to_different_harness_binaries_in_one_run() {
    let bins = temp_dir("bins");
    let log = bins.join("calls.log");
    let fake_claude = write_fake_binary(&bins, "fake-claude", &log);
    let fake_opencode = write_fake_binary(&bins, "fake-opencode", &log);
    let extra = format!(
        r#"
[roles.implement]
harness = "claude"
model = "impl-model"

[roles.qa]
harness = "opencode"
model = "planning"

[roles.milestone_e2e]
harness = "claude"
model = "e2e-model"

[harnesses.claude]
binary_path = "{}"

[harnesses.opencode]
binary_path = "{}"
"#,
        fake_claude.display(),
        fake_opencode.display()
    );
    let repo = init_workspace(
        "routes",
        &Cfg {
            // The active harness has no binary at all: every dispatch must come from the roles.
            harness: "active = \"pi\"\nbinary_path = \"/nonexistent/pi\"",
            extra: &extra,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        Some("m1"),
    );
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    config.validate(&repo).expect("the role table validates");
    let registry = CliHarnessRegistry::from_prism_config(&config, "prism");

    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    let lines: Vec<String> = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(
        lines,
        vec![
            "fake-claude T01 implement impl-model",
            // The role's model may be an alias.
            "fake-opencode T01 perform_qa plan-model",
            "fake-claude m1 milestone e2e-model",
        ]
    );

    // Accounting names the pair that actually ran.
    assert_eq!(state.usage_by_harness["claude"].dispatches, 2);
    assert_eq!(state.usage_by_harness["opencode"].dispatches, 1);
    assert_eq!(state.usage_on_fallback.dispatches, 0);
    let usage_agents: Vec<(String, String, bool)> = state
        .events
        .iter()
        .filter(|e| e.event_type == "usage")
        .map(|e| {
            let a = e.agent.clone().expect("usage events carry the pair");
            (a.harness, a.model, a.fallback)
        })
        .collect();
    assert_eq!(
        usage_agents,
        vec![
            ("claude".to_string(), "impl-model".to_string(), false),
            ("opencode".to_string(), "plan-model".to_string(), false),
            ("claude".to_string(), "e2e-model".to_string(), false),
        ]
    );
    let board = read_board(&repo).unwrap();
    let attempts: Vec<(&str, &str)> = board
        .iter()
        .filter(|e| e.kind == BoardKind::Attempt)
        .map(|e| (e.author_role.as_str(), e.meta_str("harness").unwrap()))
        .collect();
    assert_eq!(
        attempts,
        vec![
            ("implement", "claude"),
            ("qa", "opencode"),
            ("milestone_e2e", "claude")
        ]
    );
    assert!(board
        .iter()
        .filter(|e| e.kind == BoardKind::Attempt)
        .all(|e| e.metadata["fallback"] == serde_json::json!(false)));

    let usage = run_cli(["usage"], &repo).unwrap();
    assert!(usage.contains("By harness:"), "{usage}");
    assert!(
        usage.contains("claude") && usage.contains("opencode"),
        "{usage}"
    );
    assert!(
        usage.contains("Ran on fallback: 0 of 3 dispatches"),
        "{usage}"
    );
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&bins);
}

#[test]
fn agent_resolution_order_and_ticket_level_override() {
    let repo = init_workspace(
        "resolve",
        &Cfg {
            harness: "active = \"opencode\"",
            extra: "[roles.implement]\nharness = \"claude\"\nmodel = \"m1\"\n\n[roles.planner]\nharness = \"codex\"\nmodel = \"big\"\n",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let mut ticket = dag.tickets[0].clone();
    let states = &config.state_machines.implementation.states;

    // The role table entry wins for its role.
    let implement = resolve_state_agent(&config, &states[0], &ticket);
    assert_eq!(implement.pair, AgentPair::new("claude", "m1"));
    // No entry: today's behaviour ([harness].active + the ticket's model).
    let qa = resolve_state_agent(&config, &states[1], &ticket);
    assert_eq!(qa.pair, AgentPair::new("opencode", "exec-model"));

    // A model the user assigned overrides the model of the implement-type role only...
    ticket.model_assignment.model = "plan-model".into();
    ticket.model_assignment.user_override = true;
    assert_eq!(
        resolve_state_agent(&config, &states[0], &ticket).pair,
        AgentPair::new("claude", "plan-model")
    );
    // ...and `harness:model` chooses the harness too.
    ticket.model_assignment.model = "pi:plan-model".into();
    assert_eq!(
        resolve_state_agent(&config, &states[0], &ticket).pair,
        AgentPair::new("pi", "plan-model")
    );
    assert_eq!(
        resolve_state_agent(&config, &states[1], &ticket).pair,
        AgentPair::new("opencode", "plan-model"),
        "QA keeps the active harness; only the implement-type role takes the harness prefix"
    );

    // The planner pass and plan generation use role `planner`.
    assert_eq!(
        prism_core::planner_agent(&config).pair,
        AgentPair::new("codex", "big")
    );
    assert_eq!(
        prism_core::resolve_plan_models(&config, &prism_core::PlanRequest::default()).0,
        "big"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn assigning_harness_colon_model_through_the_api_routes_the_implementer() {
    let repo = init_workspace(
        "assign-harness",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    assert!(prism_core::assign_ticket(&repo, "T01", Some("claude:plan-model")).unwrap());
    let registry = FakeRegistry::default()
        .with(FakeHarness::always_advance("claude"))
        .with(FakeHarness::always_advance("opencode"));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let implement: Vec<String> = registry.get("claude").states_for("T01");
    assert_eq!(implement, vec!["implement"]);
    assert_eq!(registry.get("claude").dispatches()[0].model, "plan-model");
    assert_eq!(
        registry.get("opencode").states_for("T01"),
        vec!["perform_qa"]
    );
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// 3 + 5. Fallbacks
// ---------------------------------------------------------------------------------------------

/// `claude` answers every real dispatch with `limit`; probes and other harnesses advance.
fn limited_claude(limit: &'static str) -> FakeHarness {
    FakeHarness::new(
        "claude",
        Box::new(move |inv, _| {
            if is_probe(inv) {
                advance("probe ok")
            } else {
                failure(1, "", limit)
            }
        }),
    )
}

#[test]
fn fallback_by_model_sends_the_role_to_the_mapped_pair_and_stops_dispatching_to_the_exhausted_one()
{
    let extra = format!(
        "{ROLES_CLAUDE_IMPLEMENT}\n[[fallbacks]]\nharness = \"claude\"\nmodel = \"m1\"\nto = {{ harness = \"opencode\", model = \"claude-agent/m1\" }}\n"
    );
    let repo = init_workspace(
        "fallback-model",
        &Cfg {
            runner: "backoff_secs = []",
            extra: &extra,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &["T01"])],
        None,
    );
    let registry = FakeRegistry::default()
        .with(limited_claude(AGY_QUOTA_STDERR))
        .with(FakeHarness::always_advance("opencode"));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    // One failed dispatch marked the pair exhausted; T02 never touched it.
    assert_eq!(
        registry.get("claude").dispatches().len(),
        1,
        "tickets must not each burn a dispatch on an exhausted pair"
    );
    let opencode = registry.get("opencode").dispatches();
    let implement_models: Vec<(&str, &str)> = opencode
        .iter()
        .filter(|c| c.state == "implement")
        .map(|c| (c.ticket.as_str(), c.model.as_str()))
        .collect();
    assert_eq!(
        implement_models,
        vec![("T01", "claude-agent/m1"), ("T02", "claude-agent/m1")]
    );

    // The pair is still listed as exhausted, with the resume time the harness reported.
    assert_eq!(state.waiting_for_usage.len(), 1);
    let wait = &state.waiting_for_usage[0];
    assert_eq!(wait.pair, AgentPair::new("claude", "m1"));
    let resume = wait.resume_at_epoch_secs.expect("agy reports a duration");
    let expected = now_secs() + 79 * 3600 + 51 * 60 + 36;
    assert!(resume.abs_diff(expected) < 120, "{resume} vs {expected}");
    assert!(wait.reason.contains("Individual quota reached"));
    assert!(wait.tickets.is_empty(), "nothing waits: the fallback ran");

    // Accounting: the fallback dispatches are flagged everywhere.
    assert_eq!(state.usage_on_fallback.dispatches, 2);
    let fallback_events = state
        .events
        .iter()
        .filter(|e| e.event_type == "usage" && e.agent.as_ref().is_some_and(|a| a.fallback))
        .count();
    assert_eq!(fallback_events, 2);
    let board = read_board(&repo).unwrap();
    let fallback_attempts = board
        .iter()
        .filter(|e| {
            e.kind == BoardKind::Attempt
                && e.metadata.get("fallback") == Some(&serde_json::json!(true))
                && e.meta_str("harness") == Some("opencode")
        })
        .count();
    assert_eq!(fallback_attempts, 2);
    let usage = run_cli(["usage"], &repo).unwrap();
    assert!(
        usage.contains("Ran on fallback: 2 of 4 dispatches"),
        "{usage}"
    );
    let status = run_cli(["status"], &repo).unwrap();
    assert!(status.contains("Out of usage: claude / m1"), "{status}");
    assert!(status.contains("implement: claude / m1"), "{status}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn role_fallback_beats_the_model_table() {
    let extra = r#"
[roles.implement]
harness = "claude"
model = "m1"
fallback = { harness = "pi", model = "role-choice" }

[[fallbacks]]
harness = "claude"
model = "m1"
to = { harness = "opencode", model = "table-choice" }
"#;
    let repo = init_workspace(
        "fallback-role",
        &Cfg {
            runner: "backoff_secs = []",
            extra,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let registry = FakeRegistry::default()
        .with(limited_claude(CLAUDE_LIMIT))
        .with(FakeHarness::always_advance("opencode"))
        .with(FakeHarness::always_advance("pi"));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let pi = registry.get("pi").dispatches();
    assert_eq!(pi.len(), 1);
    assert_eq!(
        (pi[0].state.as_str(), pi[0].model.as_str()),
        ("implement", "role-choice")
    );
    assert!(
        registry
            .get("opencode")
            .dispatches()
            .iter()
            .all(|c| c.model != "table-choice"),
        "the by-model table must not be used when the role names its own fallback"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn fallback_chain_skips_a_fallback_that_is_itself_exhausted() {
    let extra = format!(
        "{ROLES_CLAUDE_IMPLEMENT}\n[[fallbacks]]\nharness = \"claude\"\nmodel = \"m1\"\nto = {{ harness = \"opencode\", model = \"second\" }}\n\n[[fallbacks]]\nharness = \"opencode\"\nmodel = \"second\"\nto = {{ harness = \"pi\", model = \"third\" }}\n"
    );
    let repo = init_workspace(
        "fallback-chain",
        &Cfg {
            runner: "backoff_secs = []",
            extra: &extra,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &["T01"])],
        None,
    );
    let registry = FakeRegistry::default()
        .with(limited_claude(CLAUDE_LIMIT))
        .with(FakeHarness::new(
            "opencode",
            Box::new(|inv, _| {
                // Only the fallback model is out of usage on this harness; QA's model is fine.
                if inv.model.as_deref() == Some("second") && !is_probe(inv) {
                    failure(1, "", "429 Too Many Requests: rate limit exceeded")
                } else {
                    advance("ok")
                }
            }),
        ))
        .with(FakeHarness::always_advance("pi"));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let pi: Vec<(String, String)> = registry
        .get("pi")
        .dispatches()
        .into_iter()
        .map(|c| (c.ticket, c.model))
        .collect();
    assert_eq!(
        pi,
        vec![
            ("T01".to_string(), "third".to_string()),
            ("T02".to_string(), "third".to_string())
        ]
    );
    // Each exhausted pair was tried exactly once.
    assert_eq!(registry.get("claude").dispatches().len(), 1);
    assert_eq!(
        registry
            .get("opencode")
            .dispatches()
            .iter()
            .filter(|c| c.model == "second")
            .count(),
        1
    );
    let mut exhausted: Vec<String> = state
        .waiting_for_usage
        .iter()
        .map(|w| w.pair.label())
        .collect();
    exhausted.sort();
    assert_eq!(exhausted, vec!["claude / m1", "opencode / second"]);

    // The pure resolution agrees, including "wait" when the whole chain is exhausted.
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let agent = resolve_state_agent(
        &config,
        &config.state_machines.implementation.states[0],
        &dag.tickets[0],
    );
    let all_but_pi = |p: &AgentPair| p.harness != "pi";
    assert_eq!(
        choose_agent(&config, &agent, &all_but_pi),
        AgentChoice::Run {
            pair: AgentPair::new("pi", "third"),
            fallback: true
        }
    );
    assert_eq!(
        choose_agent(&config, &agent, &|_| true),
        AgentChoice::Wait {
            waiting_on: AgentPair::new("claude", "m1")
        }
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn fallback_cycles_and_bad_pairs_are_rejected_at_validation() {
    let cycle = r#"
[[fallbacks]]
harness = "claude"
model = "a"
to = { harness = "opencode", model = "b" }

[[fallbacks]]
harness = "opencode"
model = "b"
to = { harness = "claude", model = "a" }
"#;
    let repo = init_workspace(
        "cycle",
        &Cfg {
            extra: cycle,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let errors = config.validate(&repo).unwrap_err();
    let cycles: Vec<&ConfigValidationError> = errors
        .iter()
        .filter(|e| matches!(e, ConfigValidationError::FallbackCycle { .. }))
        .collect();
    assert_eq!(cycles.len(), 1, "one cycle, reported once: {errors:?}");
    assert!(cycles[0]
        .to_string()
        .contains("claude/a -> opencode/b -> claude/a"));
    // `prism validate`-style reporting reaches the user through the CLI too.
    let via_cli = run_cli(["status"], &repo);
    assert!(
        via_cli.is_ok(),
        "status still works on an invalid fallback table"
    );

    // A role whose own fallback leads back to its pair is a cycle as well; "none" never is.
    let role_cycle = r#"
[roles.implement]
harness = "claude"
model = "a"
fallback = { harness = "pi", model = "p" }

[roles.qa]
harness = "claude"
model = "q"
fallback = "none"

[[fallbacks]]
harness = "pi"
model = "p"
to = { harness = "claude", model = "a" }

[[fallbacks]]
harness = "codex"
model = "x"
to = "none"

[[fallbacks]]
harness = "codex"
model = "x"
to = "none"

[[fallbacks]]
harness = "telepathy"
model = "y"
to = { harness = "opencode", model = "" }
"#;
    fs::write(
        repo.join("prism.config.toml"),
        config_text(&Cfg {
            extra: role_cycle,
            ..Cfg::default()
        }),
    )
    .unwrap();
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let errors = config.validate(&repo).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, ConfigValidationError::FallbackCycle { chain } if chain.contains("pi/p"))),
        "{errors:?}"
    );
    assert!(errors.contains(&ConfigValidationError::DuplicateFallback {
        harness: "codex".into(),
        model: "x".into()
    }));
    assert!(errors
        .iter()
        .any(|e| matches!(e, ConfigValidationError::UnknownHarness { harness, .. } if harness == "telepathy")));
    assert!(errors
        .iter()
        .any(|e| matches!(e, ConfigValidationError::IncompleteAgentPair { .. })));

    // A chain without a cycle validates.
    let chain = r#"
[[fallbacks]]
harness = "claude"
model = "a"
to = { harness = "opencode", model = "b" }

[[fallbacks]]
harness = "opencode"
model = "b"
to = { harness = "pi", model = "c" }

[[fallbacks]]
harness = "pi"
model = "c"
to = "none"
"#;
    fs::write(
        repo.join("prism.config.toml"),
        config_text(&Cfg {
            extra: chain,
            ..Cfg::default()
        }),
    )
    .unwrap();
    PrismConfig::load_from_file(repo.join("prism.config.toml"))
        .unwrap()
        .validate(&repo)
        .expect("a chain is not a cycle");
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// 4. Resume-time parsing
// ---------------------------------------------------------------------------------------------

/// The usage-limit wordings of the factory `deviation-markers.md`.
fn markers() -> prism_core::screening::Markers {
    prism_core::screening::Markers::parse(include_str!(
        "../.prism/prompts/shared/deviation-markers.md"
    ))
}

#[test]
fn resume_time_is_parsed_from_the_verified_error_texts() {
    let now = 1_800_000_000u64;

    // Antigravity: a duration, on stderr and in the JSON envelope.
    let agy =
        detect_usage_limit(&markers(), AGY_QUOTA_STDERR, now).expect("agy quota is a usage limit");
    assert_eq!(
        agy.resume_at_epoch_secs,
        Some(now + 79 * 3600 + 51 * 60 + 36)
    );
    assert!(agy.reason.starts_with("error: Individual quota reached."));
    let agy_json = detect_usage_limit(&markers(), AGY_QUOTA_JSON, now).unwrap();
    assert_eq!(
        agy_json.resume_at_epoch_secs,
        Some(now + 79 * 3600 + 51 * 60 + 28)
    );

    // Generic duration wording.
    assert_eq!(
        parse_resume_time("rate limit exceeded, retry after 30 seconds", now),
        Some(now + 30)
    );
    assert_eq!(
        parse_resume_time("Quota exhausted. Try again in 2 hours.", now),
        Some(now + 7200)
    );

    // Unknown: a limit, but no time to parse, so PRISM polls.
    let unknown = detect_usage_limit(&markers(), "API Error: 429 Too Many Requests", now).unwrap();
    assert_eq!(unknown.resume_at_epoch_secs, None);
    assert_eq!(parse_resume_time("come back later", now), None);

    // Not a limit at all.
    assert!(detect_usage_limit(&markers(), "segmentation fault", now).is_none());
    assert!(detect_usage_limit(&markers(), "upstream is Overloaded, try later", now).is_none());
}

#[test]
fn the_claude_wording_is_a_usage_limit_without_a_clock_time_and_a_test_log_is_not() {
    let now = now_secs();
    let root = tempdir::make("claude-limit");
    let envelope = format!(
        "{{\"type\":\"result\",\"is_error\":true,\"result\":\"{}\",\"session_id\":\"s\"}}",
        CLAUDE_LIMIT
    );
    // A failed run: the limit in stderr, or in the JSON envelope on stdout.
    for (stdout, stderr) in [("", CLAUDE_LIMIT), (envelope.as_str(), "")] {
        let err = HarnessError::NonZeroExit {
            binary: "claude".into(),
            exit_code: Some(1),
            stdout: stdout.into(),
            stderr: stderr.into(),
        };
        let limit = prism_core::agents::usage_limit_from_error(&root, &err, now)
            .expect("the Claude wording is a usage limit");
        assert_eq!(limit.resume_at_epoch_secs, None, "no clock time is parsed");
    }
    // A failing test log on stdout that mentions 429 is not a usage limit.
    let log = HarnessError::NonZeroExit {
        binary: "opencode".into(),
        exit_code: Some(1),
        stdout: "FAIL tests/api.test.ts: expected 429 Too Many Requests\n".into(),
        stderr: String::new(),
    };
    assert!(prism_core::agents::usage_limit_from_error(&root, &log, now).is_none());
    // Exit 0 with the limit message instead of a signal is still a usage limit.
    let missing_signal = HarnessError::MissingSignal {
        stdout: CLAUDE_LIMIT.to_string(),
    };
    assert!(prism_core::agents::usage_limit_from_error(&root, &missing_signal, now).is_some());
    // An agent merely writing about rate limits without a signal is NOT a usage limit.
    let chatter = HarnessError::MissingSignal {
        stdout: "I added a rate limit middleware and a 429 handler.".into(),
    };
    assert!(prism_core::agents::usage_limit_from_error(&root, &chatter, now).is_none());
}

// ---------------------------------------------------------------------------------------------
// 5. Waiting
// ---------------------------------------------------------------------------------------------

#[test]
fn none_at_role_level_waits_even_when_the_model_has_a_fallback_then_resumes_on_the_main_pair() {
    let extra = r#"
[roles.implement]
harness = "claude"
model = "m1"
fallback = "none"

[[fallbacks]]
harness = "claude"
model = "m1"
to = { harness = "opencode", model = "table-choice" }
"#;
    let repo = init_workspace(
        "role-none",
        &Cfg {
            runner: "backoff_secs = []",
            extra,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let calls = AtomicUsize::new(0);
    let registry = FakeRegistry::default()
        .with(FakeHarness::new(
            "claude",
            Box::new(move |_, _| {
                // Out of usage once, with a reset time two seconds away; fine afterwards.
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    failure(3, "", "error: Individual quota reached. Resets in 0h0m2s.")
                } else {
                    advance("ok")
                }
            }),
        ))
        .with(FakeHarness::always_advance("opencode"));
    let started = Instant::now();
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert!(
        started.elapsed() >= Duration::from_millis(900),
        "the run slept until the reset time instead of exiting"
    );
    assert!(
        registry
            .get("opencode")
            .dispatches()
            .iter()
            .all(|c| c.state != "implement"),
        "\"none\" at role level must win over the model's fallback"
    );
    let claude = registry.get("claude").calls();
    let phases: Vec<&str> = claude.iter().map(|c| c.phase.as_str()).collect();
    assert_eq!(
        phases,
        vec![
            "slice_implementation",
            "usage_probe",
            "slice_implementation"
        ],
        "failed dispatch, one probe at the reset time, then the dispatch on the main pair"
    );
    assert!(state.waiting_for_usage.is_empty());
    assert!(state.tickets["T01"].waiting_for_usage.is_none());
    assert_eq!(state.usage_on_fallback.dispatches, 0);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_run_where_everything_waits_stays_alive_surfaces_the_wait_and_completes_after_recovery() {
    let extra = "[roles.implement]\nharness = \"claude\"\nmodel = \"m1\"\n\n[roles.qa]\nharness = \"claude\"\nmodel = \"m1\"\n";
    let repo = init_workspace(
        "all-waiting",
        &Cfg {
            // No reset time in the error: PRISM polls on the (short, overridden) schedule.
            runner: "backoff_secs = []\nusage_probe_secs = [1]",
            extra,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    let limited = Arc::new(AtomicBool::new(true));
    let limited_in_script = limited.clone();
    let registry = FakeRegistry::default().with(FakeHarness::new(
        "claude",
        Box::new(move |_, _| {
            if limited_in_script.load(Ordering::SeqCst) {
                failure(1, "", "You've hit your usage limit.")
            } else {
                advance("ok")
            }
        }),
    ));

    let final_state = std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            run_orchestrator_with_registry(&repo, &opts(2), &registry, &FakeCommands::all_pass())
        });
        // While the pair is out of usage the run is alive, RUNNING, and says what waits on what.
        let deadline = Instant::now() + Duration::from_secs(20);
        let waiting_state = loop {
            assert!(
                Instant::now() < deadline,
                "the wait never showed in run state"
            );
            if let Ok(Some(state)) = load_run_state(&repo) {
                let both_wait = ["T01", "T02"].iter().all(|id| {
                    state
                        .tickets
                        .get(*id)
                        .is_some_and(|t| t.waiting_for_usage.is_some())
                });
                // At least one failed probe, so the growing schedule is exercised too.
                if both_wait && state.waiting_for_usage.iter().any(|w| w.probes >= 1) {
                    break state;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(!run.is_finished(), "the run must not exit while work waits");
        assert_eq!(waiting_state.status, RunStatus::Running);
        let wait = &waiting_state.waiting_for_usage[0];
        assert_eq!(wait.pair, AgentPair::new("claude", "m1"));
        assert_eq!(wait.resume_at_epoch_secs, None);
        assert!(wait.next_probe_at_epoch_secs >= wait.since_epoch_secs);
        assert!(wait.reason.contains("usage limit"));
        let mut tickets = wait.tickets.clone();
        tickets.sort();
        assert_eq!(tickets, vec!["T01", "T02"]);
        for id in ["T01", "T02"] {
            let ts = &waiting_state.tickets[id];
            assert_eq!(
                ts.status,
                TicketStatus::InProgress,
                "waiting is neither blocked nor terminal"
            );
            assert!(ts.escalation.is_none());
            let marker = ts.waiting_for_usage.as_ref().unwrap();
            assert_eq!(
                (marker.harness.as_str(), marker.model.as_str()),
                ("claude", "m1")
            );
        }
        // Board + run events + CLI.
        let board = read_board(&repo).unwrap();
        let notes: Vec<_> = board
            .iter()
            .filter(|e| e.meta_str("outcome") == Some("waiting_for_usage"))
            .collect();
        assert_eq!(notes.len(), 2, "one board entry per waiting ticket");
        assert!(notes[0].body.contains("is waiting for usage until"));
        assert!(waiting_state
            .events
            .iter()
            .any(|e| e.event_type == "usage_wait"
                && e.message
                    .contains("All remaining work is waiting for usage")));
        let status = run_cli(["status"], &repo).unwrap();
        assert!(status.contains("Out of usage: claude / m1"), "{status}");
        assert!(status.contains("Waiting for usage: "), "{status}");
        assert!(status.contains("T01") && status.contains("T02"), "{status}");

        // The second ticket never dispatched to the exhausted pair at all... (the two tickets
        // started in the same wave, so at most both tried once).
        let failed_dispatches = registry.get("claude").dispatches().len();
        assert!(failed_dispatches <= 2, "{failed_dispatches}");

        limited.store(false, Ordering::SeqCst);
        run.join().unwrap().unwrap()
    });

    assert_eq!(final_state.status, RunStatus::Completed);
    assert!(final_state.waiting_for_usage.is_empty());
    for id in ["T01", "T02"] {
        assert_eq!(final_state.tickets[id].status, TicketStatus::Verified);
        assert!(final_state.tickets[id].waiting_for_usage.is_none());
    }
    assert!(final_state
        .events
        .iter()
        .any(|e| e.event_type == "usage_wait" && e.message.contains("is available again")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_pause_request_ends_a_usage_sleep_promptly() {
    let repo = init_workspace(
        "wait-pause",
        &Cfg {
            // The next probe is a long way off.
            runner: "backoff_secs = []\nusage_probe_secs = [3600]",
            extra: ROLES_CLAUDE_IMPLEMENT,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let registry = FakeRegistry::default()
        .with(limited_claude("429 Too Many Requests"))
        .with(FakeHarness::always_advance("opencode"));
    let pause = Arc::new(AtomicBool::new(false));
    let options = prism_core::RunnerOptions {
        max_parallel: 1,
        pause_flag: Some(pause.clone()),
        ..Default::default()
    };
    let state = std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            run_orchestrator_with_registry(&repo, &options, &registry, &FakeCommands::all_pass())
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        while load_run_state(&repo)
            .ok()
            .flatten()
            .is_none_or(|s| s.tickets["T01"].waiting_for_usage.is_none())
        {
            assert!(
                Instant::now() < deadline,
                "the ticket never started waiting"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let asked = Instant::now();
        pause.store(true, Ordering::SeqCst);
        let state = run.join().unwrap().unwrap();
        assert!(
            asked.elapsed() < Duration::from_secs(5),
            "a pause must not wait for the next probe"
        );
        state
    });
    assert_eq!(state.status, RunStatus::Paused);
    // The wait survives the pause: the next run picks it up where it was.
    assert_eq!(state.waiting_for_usage.len(), 1);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn waiting_longer_than_max_usage_wait_blocks_the_ticket_with_harness_unavailable() {
    let repo = init_workspace(
        "max-wait",
        &Cfg {
            runner: "backoff_secs = []\nusage_probe_secs = [1]\nmax_usage_wait_secs = 2",
            extra: ROLES_CLAUDE_IMPLEMENT,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    // Out of usage for good: dispatches and probes alike.
    let registry = FakeRegistry::default().with(FakeHarness::new(
        "claude",
        Box::new(|_, _| failure(1, "", "monthly quota exhausted")),
    ));
    let started = Instant::now();
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(state.status, RunStatus::Blocked);
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::Blocked);
    let esc = t01.escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "harness_unavailable");
    assert!(
        esc.reason.contains("max_usage_wait_secs = 2"),
        "{}",
        esc.reason
    );
    assert!(t01.waiting_for_usage.is_none());
    assert_eq!(
        registry.get("claude").dispatches().len(),
        1,
        "the ticket was dispatched once, then only cheap probes ran"
    );
    assert!(
        registry.get("claude").calls().len() >= 2,
        "at least one probe"
    );
    assert!(state.waiting_for_usage[0].gave_up);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_fallback_dispatch_starts_a_fresh_session_and_new_dispatches_return_to_the_main_pair() {
    // Sessions are never resumed across pairs: the implementer's second dispatch runs on the
    // fallback and must not carry the main pair's session; its third is back on the main pair.
    struct Sessioned(FakeHarness, &'static str);
    impl HarnessAdapter for Sessioned {
        fn name(&self) -> &str {
            self.0.name()
        }
        fn build_command(&self, inv: &HarnessInvocation) -> prism_core::HarnessCommandSpec {
            self.0.build_command(inv)
        }
        fn invoke(
            &self,
            inv: &HarnessInvocation,
        ) -> Result<prism_core::HarnessOutput, HarnessError> {
            let mut out = self.0.invoke(inv)?;
            out.session_id = Some(self.1.to_string());
            Ok(out)
        }
        fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
            self.0.discover_models()
        }
        fn session_support(&self) -> SessionSupport {
            SessionSupport::Reported
        }
    }
    struct Two {
        claude: Sessioned,
        opencode: Sessioned,
    }
    impl prism_core::HarnessRegistry for Two {
        fn adapter<'a>(
            &'a self,
            harness: &str,
        ) -> Result<Arc<dyn HarnessAdapter + Send + Sync + 'a>, HarnessError> {
            struct Ref<'a>(&'a Sessioned);
            impl HarnessAdapter for Ref<'_> {
                fn name(&self) -> &str {
                    self.0.name()
                }
                fn build_command(&self, i: &HarnessInvocation) -> prism_core::HarnessCommandSpec {
                    self.0.build_command(i)
                }
                fn invoke(
                    &self,
                    i: &HarnessInvocation,
                ) -> Result<prism_core::HarnessOutput, HarnessError> {
                    self.0.invoke(i)
                }
                fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
                    self.0.discover_models()
                }
                fn session_support(&self) -> SessionSupport {
                    self.0.session_support()
                }
            }
            Ok(Arc::new(Ref(if harness == "claude" {
                &self.claude
            } else {
                &self.opencode
            })))
        }
    }

    let extra = r#"
[roles.implement]
harness = "claude"
model = "m1"
fallback = { harness = "opencode", model = "alt" }
"#;
    let repo = init_workspace(
        "fallback-session",
        &Cfg {
            runner: "backoff_secs = []\nusage_probe_secs = [1]",
            extra,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let claude_implements = AtomicUsize::new(0);
    let qa_runs = AtomicUsize::new(0);
    let registry = Two {
        claude: Sessioned(
            FakeHarness::new(
                "claude",
                Box::new(move |inv, _| {
                    if is_probe(inv) {
                        return advance("probe ok");
                    }
                    // First implement works; the rework dispatch hits the limit once.
                    match claude_implements.fetch_add(1, Ordering::SeqCst) {
                        1 => failure(1, "", "429 rate limit exceeded"),
                        _ => advance("built"),
                    }
                }),
            ),
            "claude-session",
        ),
        opencode: Sessioned(
            FakeHarness::new(
                "opencode",
                Box::new(move |inv, _| {
                    if is_implement(inv) || is_probe(inv) {
                        return advance("built on fallback");
                    }
                    // QA: send it back twice (after the fallback round, wait for the probe so the
                    // main pair is available again), then approve.
                    match qa_runs.fetch_add(1, Ordering::SeqCst) {
                        0 => regress("implement", "first findings"),
                        1 => {
                            std::thread::sleep(Duration::from_millis(1300));
                            regress("implement", "second findings")
                        }
                        _ => advance("approved"),
                    }
                }),
            ),
            "opencode-session",
        ),
    };
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert!(
        state.waiting_for_usage.is_empty(),
        "the probe found the main pair available again"
    );

    let claude: Vec<(String, Option<String>)> = registry
        .claude
        .0
        .dispatches()
        .into_iter()
        .map(|c| (c.state, c.session))
        .collect();
    let opencode_impl: Vec<Option<String>> = registry
        .opencode
        .0
        .dispatches()
        .into_iter()
        .filter(|c| c.state == "implement")
        .map(|c| c.session)
        .collect();
    assert_eq!(
        opencode_impl,
        vec![None],
        "the fallback dispatch starts a fresh session, never the main pair's"
    );
    assert_eq!(claude[0], ("implement".to_string(), None));
    assert_eq!(
        claude[1],
        ("implement".to_string(), Some("claude-session".to_string())),
        "the dispatch that hit the limit resumed the main pair's own session"
    );
    let last = claude.last().unwrap();
    assert_eq!(last.0, "implement");
    assert_eq!(
        last.1, None,
        "back on the main pair after a fallback round: a fresh session, not the fallback's"
    );
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// 6. Evidence capture
// ---------------------------------------------------------------------------------------------

#[test]
fn a_usage_limit_is_captured_at_once_and_the_cross_check_records_both_outcomes() {
    for (name, cross_reply_is_limit, expected_allowance, expected_outcome) in [
        ("separate", false, "separate", "succeeded"),
        ("shared", true, "shared", "limited"),
    ] {
        let repo = init_workspace(
            &format!("capture-{name}"),
            &Cfg {
                runner: "backoff_secs = [0]\nmax_usage_wait_secs = 0\nlimit_cross_check = { harness = \"opencode\", model = \"claude-agent/claude-haiku-5-5\" }",
                extra: ROLES_CLAUDE_IMPLEMENT,
                ..Cfg::default()
            },
            "implement",
            &[("T01", &[])],
            None,
        );
        let registry = FakeRegistry::default()
            .with(FakeHarness::new(
                "claude",
                Box::new(|_, _| failure(3, AGY_QUOTA_JSON, AGY_QUOTA_STDERR)),
            ))
            .with(FakeHarness::new(
                "opencode",
                Box::new(move |_, _| {
                    if cross_reply_is_limit {
                        failure(1, "", CLAUDE_LIMIT)
                    } else {
                        advance("OK")
                    }
                }),
            ));
        let before = now_secs();
        let state =
            run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
                .unwrap();
        // max_usage_wait_secs = 0: never wait, block at once.
        assert_eq!(state.status, RunStatus::Blocked, "{name}");
        assert_eq!(
            state.tickets["T01"].escalation.as_ref().unwrap().kind,
            "harness_unavailable"
        );

        // Exactly one capture per episode, although the back-off retried the dispatch.
        assert_eq!(registry.get("claude").dispatches().len(), 2, "{name}");
        let found = captures(&repo);
        assert_eq!(found.len(), 1, "{name}");
        let capture = &found[0];
        assert_eq!(capture.harness, "claude");
        assert_eq!(capture.model, "m1");
        assert_eq!(capture.exit_code, Some(3));
        assert_eq!(capture.stdout, AGY_QUOTA_JSON, "raw stdout, untouched");
        assert_eq!(capture.stderr, AGY_QUOTA_STDERR, "raw stderr, untouched");
        assert!(capture.timestamp_epoch_secs >= before);
        assert_eq!(capture.role.as_deref(), Some("implement"));
        assert_eq!(capture.subject.as_deref(), Some("T01"));
        assert!(capture.resume_at_epoch_secs.is_some());
        let file = fs::read_dir(repo.join(LIMIT_CAPTURES_REL_DIR))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .find(|n| !n.ends_with(".cross-check.json"))
            .unwrap();
        assert!(
            file.starts_with(&capture.timestamp_epoch_secs.to_string())
                && file.ends_with("-claude.json"),
            "{file}"
        );

        // The cross-check ran once, through the configured pair, and its verdict is recorded.
        let cross_calls: Vec<Call> = registry
            .get("opencode")
            .calls()
            .into_iter()
            .filter(|c| c.phase == "limit_cross_check")
            .collect();
        assert_eq!(cross_calls.len(), 1, "{name}");
        assert_eq!(cross_calls[0].model, "claude-agent/claude-haiku-5-5");
        assert!(cross_calls[0].prompt.len() < 80, "a tiny prompt");
        assert_eq!(
            capture.cross_check_allowance.as_deref(),
            Some(expected_allowance),
            "{name}"
        );
        let cross = capture.cross_check.as_ref().unwrap();
        assert_eq!(cross.outcome, expected_outcome);
        // The cross-check is a real call: it is counted, under role `probe`.
        assert_eq!(state.usage_by_role["probe"].dispatches, 1, "{name}");
        assert_eq!(state.usage_by_harness["opencode"].dispatches, 1, "{name}");
        assert_eq!(cross.harness, "opencode");
        if cross_reply_is_limit {
            assert!(cross.stderr.contains("5-hour limit"), "raw output is kept");
        }
        assert!(
            fs::read_dir(repo.join(LIMIT_CAPTURES_REL_DIR))
                .unwrap()
                .flatten()
                .any(|e| e
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".cross-check.json")),
            "the cross-check's raw output is saved alongside"
        );
        let _ = fs::remove_dir_all(&repo);
    }
}

#[test]
fn capture_problems_never_fail_the_run() {
    let repo = init_workspace(
        "capture-broken",
        &Cfg {
            // The cross-check names a harness the registry cannot build.
            runner: "backoff_secs = []\nmax_usage_wait_secs = 0\nlimit_cross_check = { harness = \"codex\", model = \"x\" }",
            extra: ROLES_CLAUDE_IMPLEMENT,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    // The captures directory cannot be created: a file is in the way.
    fs::create_dir_all(repo.join(".prism/state")).unwrap();
    fs::write(repo.join(LIMIT_CAPTURES_REL_DIR), "in the way").unwrap();
    let registry = FakeRegistry::default().with(limited_claude(CLAUDE_LIMIT));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .expect("a failed capture must not fail the run");
    assert_eq!(
        state.tickets["T01"].escalation.as_ref().unwrap().kind,
        "harness_unavailable"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn single_adapter_entry_point_answers_for_every_harness_a_role_names() {
    // `run_orchestrator(…, adapter, …)` keeps working: the one adapter is the registry's answer
    // for every harness.
    let repo = init_workspace(
        "single-adapter",
        &Cfg {
            extra: "[roles.implement]\nharness = \"claude\"\nmodel = \"m1\"\n\n[roles.qa]\nharness = \"codex\"\nmodel = \"m2\"\n",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::always_advance("only");
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let seen: Vec<(String, String)> = harness
        .dispatches()
        .into_iter()
        .map(|c| (c.state, c.model))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("implement".to_string(), "m1".to_string()),
            ("perform_qa".to_string(), "m2".to_string())
        ]
    );
    let mut harnesses: Vec<&String> = state.usage_by_harness.keys().collect();
    harnesses.sort();
    assert_eq!(harnesses, vec!["claude", "codex"]);
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// 8. Antigravity JSON output: usage and sessions
// ---------------------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn agy_json_output_gives_real_usage_and_a_resumable_session() {
    let dir = temp_dir("agy");
    let args_log = dir.join("args.log");
    let mode = dir.join("mode");
    let agy = dir.join("agy");
    // A stand-in for `agy`: logs its arguments, then answers in the mode the test selected.
    write_script(
        &agy,
        &format!(
            r#"#!/usr/bin/env sh
echo "$@" >> '{args}'
case "$(cat '{mode}')" in
  ok)
    cat <<'JSON'
{{"conversation_id":"conv-42","status":"SUCCESS","response":"All done.\n{{\"signal\":\"advance\",\"summary\":\"agy built it\"}}","usage":{{"input_tokens":1200,"output_tokens":340,"cache_read_input_tokens":800}},"finished_reason":"stop"}}
JSON
    ;;
  sparse)
    printf '%s\n' '{{"response":"{{\"signal\":\"advance\",\"summary\":\"sparse\"}}"}}'
    ;;
  plain)
    echo 'plain text answer'
    echo '{{"signal":"advance","summary":"plain"}}'
    ;;
  quota)
    echo 'error: Individual quota reached. Contact your administrator. Resets in 79h51m36s.' >&2
    echo 'AGY_ERROR: {{"short_error":"RESOURCE_EXHAUSTED (code 429): Individual quota reached.","status":"RESOURCE_EXHAUSTED","error_code":429,"code_kind":"http","retryable":true}}' >&2
    echo '{{"conversation_id":"conv-42","status":"ERROR","response":"","error":"Individual quota reached. Contact your administrator. Resets in 79h51m28s.","usage":{{}},"finished_reason":"error"}}'
    exit 3
    ;;
esac
"#,
            args = args_log.display(),
            mode = mode.display()
        ),
    );
    let adapter = CliHarnessAdapter::new(HarnessKind::Antigravity, Some(agy.clone()), "prism");
    assert_eq!(
        adapter.session_support(),
        SessionSupport::Reported,
        "agy reports its conversation, so it is resumable"
    );
    let invocation = |session: Option<&str>| HarnessInvocation {
        working_dir: dir.clone(),
        prompt: "do the thing".into(),
        model: Some("gemini-neon".into()),
        skill_file: None,
        env: vec![],
        resume_session: session.map(str::to_string),
    };

    fs::write(&mode, "ok").unwrap();
    let out = adapter.invoke(&invocation(None)).unwrap();
    assert_eq!(out.signal.text(), "agy built it");
    assert!(
        out.stdout.starts_with("All done."),
        "stdout is the response text"
    );
    let usage = out.usage.expect("real usage from the JSON form");
    assert_eq!(
        (
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_read_input_tokens
        ),
        (1200, 340, 800)
    );
    assert!(!usage.estimated);
    assert_eq!(out.session_id.as_deref(), Some("conv-42"));

    // The reported conversation is what a resume passes back.
    let resumed = adapter
        .invoke(&invocation(out.session_id.as_deref()))
        .unwrap();
    assert_eq!(resumed.session_id.as_deref(), Some("conv-42"));
    let logged: Vec<String> = fs::read_to_string(&args_log)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert!(
        logged[0].starts_with("--output-format json "),
        "{}",
        logged[0]
    );
    assert!(!logged[0].contains("--conversation"));
    assert!(
        logged[1].contains("--conversation conv-42"),
        "{}",
        logged[1]
    );
    assert!(logged[1].contains("--output-format json"));

    // Missing fields are tolerated; plain text still works.
    fs::write(&mode, "sparse").unwrap();
    let sparse = adapter.invoke(&invocation(None)).unwrap();
    assert_eq!(sparse.signal.text(), "sparse");
    assert!(sparse.usage.is_none() && sparse.session_id.is_none());
    fs::write(&mode, "plain").unwrap();
    let plain = adapter.invoke(&invocation(None)).unwrap();
    assert_eq!(plain.signal.text(), "plain");
    assert!(plain.usage.is_none());

    // The verified quota error: exit 3, classified as a usage limit with its reset time, raw
    // output preserved for the capture.
    fs::write(&mode, "quota").unwrap();
    let err = adapter.invoke(&invocation(None)).unwrap_err();
    let now = now_secs();
    let limit = prism_core::agents::usage_limit_from_error(&tempdir::make("quota"), &err, now)
        .expect("a usage limit");
    let resume = limit.resume_at_epoch_secs.unwrap();
    assert!(
        resume.abs_diff(now + 79 * 3600 + 51 * 60 + 36) <= 8,
        "{resume}"
    );
    let (code, stdout, stderr) = prism_core::agents::error_raw_output(&err);
    assert_eq!(code, Some(3));
    assert!(stdout.contains("\"status\":\"ERROR\""), "{stdout}");
    assert!(stderr.contains("AGY_ERROR:"), "{stderr}");

    // The legacy `antigravity` binary keeps its plain form and has no sessions.
    let legacy = CliHarnessAdapter::new(
        HarnessKind::Antigravity,
        Some(PathBuf::from("antigravity")),
        "prism",
    );
    assert_eq!(legacy.session_support(), SessionSupport::None);
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------
// Planner role, wizard-written roles
// ---------------------------------------------------------------------------------------------

#[test]
fn the_planner_pass_runs_on_the_planner_roles_pair_and_waits_when_it_is_out_of_usage() {
    let states = E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"gate\"]",
    );
    let extra = "[roles.planner]\nharness = \"codex\"\nmodel = \"big-planner\"\n";
    let repo = init_workspace(
        "planner-role",
        &Cfg {
            // The fixture turns the planner off; the later key wins is not TOML, so set it here.
            runner: "backoff_secs = []\nusage_probe_secs = [1]",
            extra,
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    // Turn the autonomous planner back on for this test.
    let config_path = repo.join("prism.config.toml");
    let text = fs::read_to_string(&config_path)
        .unwrap()
        .replace("max_replans_per_subject = 0", "max_replans_per_subject = 1");
    fs::write(&config_path, text).unwrap();

    let planner_calls = AtomicUsize::new(0);
    let registry = FakeRegistry::default()
        .with(FakeHarness::always_advance("opencode"))
        .with(FakeHarness::new(
            "codex",
            Box::new(move |inv, _| {
                if is_probe(inv) {
                    return advance("probe ok");
                }
                // The planner is out of usage on its first dispatch, then hands the ticket on.
                if planner_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    failure(1, "", "You've hit your usage limit.")
                } else {
                    Ok(prism_core::AgentSignal::Blocked {
                        reason: "needs a product decision".into(),
                        notes: None,
                        kind: None,
                    })
                }
            }),
        ));
    // The QA gate command fails: a planner-resolvable block.
    let commands = FakeCommands::new(Box::new(|_, _| 1));
    let state = run_orchestrator_with_registry(&repo, &opts(1), &registry, &commands).unwrap();

    let codex = registry.get("codex").dispatches();
    assert_eq!(
        codex.len(),
        2,
        "one limited dispatch, one after the pair recovered"
    );
    assert!(codex
        .iter()
        .all(|c| c.state == "planner" && c.model == "big-planner"));
    assert!(
        registry
            .get("opencode")
            .dispatches()
            .iter()
            .all(|c| c.state != "planner"),
        "the active harness never ran the planner"
    );
    // The limited dispatch did not spend the ticket's only planner intervention.
    assert_eq!(state.replan_attempts["T01"], 1);
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "usage_wait" && e.message.contains("The planner's pair")));
    // The planner dispatch plus the availability probe (counted under role `probe`).
    assert_eq!(state.usage_by_harness["codex"].dispatches, 2);
    assert_eq!(state.usage_by_role["planner"].dispatches, 1);
    assert_eq!(state.usage_by_role["probe"].dispatches, 1);
    assert!(state.needs_human.contains_key("T01"));
    assert_eq!(state.status, RunStatus::Blocked);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn project_setup_writes_roles_for_planner_implement_qa_and_milestone() {
    let mut config = prism_core::starter_config("claude", "sonnet", "haiku");
    let setup = prism_core::ProjectSetup {
        harness: "claude".into(),
        planning_model: "claude-sonnet-5".into(),
        execution_model: "claude-haiku-5-5".into(),
        e2e_vision_model: None,
        advisor_model: None,
        test_strategy: prism_core::TestStrategy::E2eOnly,
        run_without_asking: true,
    };
    prism_core::apply_project_setup(&mut config, &setup, &["npm test".to_string()]);
    let pair = |role: &str| {
        let r = &config.roles[role];
        (r.harness.clone().unwrap(), r.model.clone().unwrap())
    };
    assert_eq!(pair("planner"), ("claude".into(), "claude-sonnet-5".into()));
    assert_eq!(
        pair("implement"),
        ("claude".into(), "claude-haiku-5-5".into())
    );
    assert_eq!(pair("qa"), ("claude".into(), "claude-sonnet-5".into()));
    assert_eq!(
        pair("milestone_e2e"),
        ("claude".into(), "claude-sonnet-5".into())
    );
    assert!(!config.roles.contains_key("test_author"));

    // The roles survive a save and load, next to a fallback table.
    config.fallbacks.push(prism_core::FallbackRule {
        harness: "claude".into(),
        model: "claude-haiku-5-5".into(),
        to: prism_core::FallbackTarget::Pair(AgentPair::new(
            "opencode",
            "claude-agent/claude-haiku-5-5",
        )),
    });
    config.roles.get_mut("qa").unwrap().fallback = Some(prism_core::FallbackTarget::None);
    let dir = temp_dir("setup-roles");
    let path = dir.join("prism.config.toml");
    config.save_to_file(&path).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("[roles.implement]") && text.contains("[[fallbacks]]"),
        "{text}"
    );
    assert!(text.contains("fallback = \"none\""), "{text}");
    let reloaded = PrismConfig::load_from_file(&path).unwrap();
    assert_eq!(reloaded.roles, config.roles);
    assert_eq!(reloaded.fallbacks, config.fallbacks);

    // A config written before phase 4 (no roles, no fallbacks, no new runner keys) still loads
    // and behaves as before.
    let old = prism_core::starter_config("opencode", "a", "b");
    let old_text = toml::to_string_pretty(&old).unwrap();
    assert!(!old_text.contains("[roles") && !old_text.contains("fallbacks"));
    let old_loaded: PrismConfig = toml::from_str(&old_text).unwrap();
    assert!(old_loaded.roles.is_empty() && old_loaded.fallbacks.is_empty());
    assert_eq!(
        old_loaded.runner_config().usage_probe_secs,
        vec![300, 900, 1800]
    );
    assert_eq!(old_loaded.runner_config().max_usage_wait_secs, 172_800);
    assert!(old_loaded.runner_config().limit_cross_check.is_none());
    let _ = fs::remove_dir_all(&dir);
}

/// Prompts of every dispatch of a one-ticket run of a project with `profile`.
fn prompts_of_a_run(tag: &str, profile: &str, extra: &str) -> Vec<(String, String)> {
    let repo = init_workspace(
        tag,
        &Cfg {
            extra,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let mut dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    dag.domain_profile = Some(profile.into());
    dag.conventions.e2e_test_globs = vec!["e2e/**".into()];
    dag.save_to_file(repo.join(".prism/tickets-dag.json"))
        .unwrap();
    run_git(&repo, &["commit", "-q", "-am", "profile"]);
    let registry = FakeRegistry::default().with(FakeHarness::always_advance("opencode"));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let prompts = registry
        .get("opencode")
        .dispatches()
        .into_iter()
        .map(|c| (c.state, c.prompt))
        .collect();
    let _ = fs::remove_dir_all(&repo);
    prompts
}

#[test]
fn the_dispatched_implement_and_qa_prompts_carry_the_ui_guide_only_for_a_graphical_app() {
    let ui = prompts_of_a_run("ui-guide-on", "ui_ux_app", "");
    assert!(
        ui.len() >= 2,
        "{:?}",
        ui.iter().map(|(s, _)| s).collect::<Vec<_>>()
    );
    for (state, prompt) in &ui {
        assert!(prompt.contains("ui-guide.md"), "{state}: {prompt}");
        // The builder reads the guide's "Quick card"; the reviewer cites its rule ids.
        if state == "implement" {
            assert!(prompt.contains("Quick card"), "{state}");
        } else {
            assert!(prompt.contains("UI-33"), "{state}");
        }
        assert!(prompt.contains("390 x 844"), "{state}");
    }
    let none = prompts_of_a_run(
        "ui-guide-none",
        "ui_ux_app",
        "\n[design]\nsystem = \"none\"\n",
    );
    for (state, prompt) in &none {
        assert!(
            !prompt.contains("ui-guide.md") && !prompt.contains("UI-33"),
            "{state}"
        );
    }
    let cli = prompts_of_a_run("ui-guide-cli", "cli_script", "");
    for (state, prompt) in &cli {
        assert!(
            !prompt.contains("ui-guide.md") && !prompt.contains("390 x 844"),
            "{state}"
        );
    }
}
