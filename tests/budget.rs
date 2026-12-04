//! The run spending cap as a person sets and adjusts it: `max_run_usd` semantics (-1 unlimited,
//! unset, positive, invalid), `prism budget`, the one-off `--max-usd`, the planner's estimate and
//! proposal, and budget requests that never change the cap by themselves. Fakes only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::budget::{self, BudgetProposal, Defaults, RequestStatus};
use prism_core::cli::run_cli;
use prism_core::config::RunCap;
use prism_core::{
    load_run_state, read_board, run_orchestrator, PrismConfig, RunStatus, RunnerOptions, TicketDag,
    TicketKind,
};
use std::fs;
use std::path::Path;

/// Every fake dispatch reports this cost: $0.10.
const DISPATCH_MICRO_USD: u64 = 100_000;

fn harness() -> FakeHarness {
    FakeHarness::always_advance("opencode").with_cost_micro_usd(DISPATCH_MICRO_USD)
}

/// Keep tests away from the user's real price cache and the network: every test process uses
/// its own empty pricing cache and offline pricing.
fn isolate_pricing() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempdir::registered(format!("prism-test-cache-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PRISM_CACHE_DIR", &dir);
        std::env::set_var("PRISM_PRICING_OFFLINE", "1");
    });
}

fn workspace(tag: &str, runner: &str, tickets: &[(&str, &[&str])]) -> std::path::PathBuf {
    isolate_pricing();
    init_workspace(
        tag,
        &Cfg {
            runner,
            ..Cfg::default()
        },
        "implement",
        tickets,
        Some("m1"),
    )
}

fn chain() -> Vec<(&'static str, &'static [&'static str])> {
    vec![
        ("T1", &[]),
        ("T2", &["T1"]),
        ("T3", &["T2"]),
        ("T4", &["T3"]),
    ]
}

fn config_text(repo: &Path) -> String {
    fs::read_to_string(repo.join("prism.config.toml")).unwrap()
}

fn cap_cards(repo: &Path) -> usize {
    read_board(repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("spend_cap"))
        .count()
}

fn with_override(max_run_usd: f64) -> RunnerOptions {
    RunnerOptions {
        max_run_usd: Some(max_run_usd),
        ..opts(1)
    }
}

// --- semantics -------------------------------------------------------------------------------

#[test]
fn the_cap_is_unset_unlimited_or_positive_and_anything_else_is_an_error_with_a_clear_message() {
    let repo = workspace("sem", "", &[("T1", &[])]);
    let cap = |repo: &Path| PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    assert_eq!(cap(&repo).run_cap(), Ok(RunCap::Unset));
    assert_eq!(cap(&repo).runner_config().max_run_usd, None);

    budget::set_cap(&repo, -1.0).unwrap();
    assert_eq!(cap(&repo).run_cap(), Ok(RunCap::Unlimited));
    assert_eq!(
        cap(&repo).runner_config().max_run_usd,
        None,
        "unlimited limits nothing"
    );

    budget::set_cap(&repo, 12.5).unwrap();
    assert_eq!(cap(&repo).run_cap(), Ok(RunCap::Usd(12.5)));
    assert_eq!(cap(&repo).runner_config().max_run_usd, Some(12.5));

    // 0 and other negatives are refused when written and when found in the file.
    for bad in ["0", "-2", "-0.5"] {
        let text = config_text(&repo);
        let broken = budget::set_cap_in_text(&text, 1.0)
            .replace("max_run_usd = 1.0", &format!("max_run_usd = {bad}"));
        fs::write(repo.join("prism.config.toml"), broken).unwrap();
        let err = cap(&repo).run_cap().unwrap_err();
        assert!(
            err.contains("max_run_usd") && err.contains("-1 for unlimited"),
            "{err}"
        );
        let errors = cap(&repo).validate(&repo).unwrap_err();
        assert!(
            errors.iter().any(|e| e.to_string().contains("max_run_usd")),
            "{errors:?}"
        );
        // A run refuses to start on it, naming the line.
        let started = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass());
        assert!(started.unwrap_err().to_string().contains("max_run_usd"));
    }
    assert!(budget::set_cap(&repo, 0.0).is_err());
    assert!(budget::set_cap(&repo, -3.0).is_err());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_run_with_minus_one_never_pauses_at_a_cap_however_much_it_spends() {
    let repo = workspace("unlimited", "max_run_usd = -1", &chain());
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert_eq!(cap_cards(&repo), 0);
    let status = run_cli(["status"], &repo).unwrap();
    assert!(
        status.contains("Spend: $") && status.contains("(no cap)"),
        "{status}"
    );
    assert!(!status.contains("(no cap set)"), "-1 is explicit: {status}");
    let _ = fs::remove_dir_all(&repo);
}

// --- harnesses that report no cost ------------------------------------------------------------

/// Every fake dispatch reports 100 input and 10 output tokens and no cost.
fn costless() -> FakeHarness {
    FakeHarness::always_advance("opencode")
}

#[test]
fn a_harness_that_reports_no_cost_is_priced_from_its_tokens_so_the_cap_still_holds() {
    let repo = workspace("priced", "max_run_usd = 0.5", &chain());
    // $2,000 per million input tokens: each dispatch of 100 input tokens costs $0.20.
    fs::write(
        repo.join(".prism/pricing.toml"),
        "[local]\n[local.\"exec-model\"]\ninput = 2000000.0\noutput = 0.0\n",
    )
    .unwrap();
    let done = run_orchestrator(&repo, &opts(1), &costless(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Paused, "{:#?}", done.events);
    let spent: u64 = done.usage_by_model.values().map(|u| u.cost_micro_usd).sum();
    assert!(
        spent >= 500_000,
        "the cap was reached by estimated cost: {spent}"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_cloud_pair_with_no_cost_and_no_price_is_refused_once_the_cap_cannot_see_it() {
    let repo = workspace("unpriced", "max_run_usd = 5.0", &chain());
    let done = run_orchestrator(&repo, &opts(1), &costless(), &FakeCommands::all_pass()).unwrap();
    let blocked: Vec<&String> = done
        .tickets
        .iter()
        .filter(|(_, t)| t.status == prism_core::TicketStatus::Blocked)
        .map(|(id, _)| id)
        .collect();
    assert!(!blocked.is_empty(), "{:#?}", done.events);
    let reason = &done.tickets[blocked[0]].escalation.as_ref().unwrap().reason;
    assert!(reason.contains("its cost cannot be counted"), "{reason}");
    let _ = fs::remove_dir_all(&repo);
}

// --- --max-usd -------------------------------------------------------------------------------

#[test]
fn max_usd_overrides_the_config_for_that_run_and_is_kept_in_the_run_state_and_the_card() {
    // The config is generous; the one-off cap is what stops the run.
    let repo = workspace("override", "max_run_usd = 100.0", &chain());
    let done = run_orchestrator(
        &repo,
        &with_override(0.45),
        &harness(),
        &FakeCommands::all_pass(),
    )
    .unwrap();
    assert_eq!(done.status, RunStatus::Paused, "{:#?}", done.events);
    assert_eq!(done.max_run_usd_override, Some(0.45));
    assert_eq!(
        load_run_state(&repo).unwrap().unwrap().max_run_usd_override,
        Some(0.45)
    );
    let card = read_board(&repo)
        .unwrap()
        .into_iter()
        .find(|e| e.meta_str("outcome") == Some("spend_cap"))
        .unwrap();
    assert!(
        card.body.contains("0.45"),
        "the card shows this run's cap: {}",
        card.body
    );
    let status = run_cli(["status"], &repo).unwrap();
    assert!(
        status.contains("of $0.45") && status.contains("--max-usd"),
        "{status}"
    );

    // Resuming without the flag keeps the run's cap; the person's own `budget set` replaces it.
    let still = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(still.status, RunStatus::Paused);
    run_cli(["budget", "set", "100"], &repo).unwrap();
    assert_eq!(
        load_run_state(&repo).unwrap().unwrap().max_run_usd_override,
        None
    );
    let finished =
        run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        finished.status,
        RunStatus::Completed,
        "{:#?}",
        finished.events
    );
    let _ = fs::remove_dir_all(&repo);

    // -1 as the override lifts a low configured cap for that run.
    let repo = workspace("override-unlimited", "max_run_usd = 0.05", &chain());
    let done = run_orchestrator(
        &repo,
        &with_override(-1.0),
        &harness(),
        &FakeCommands::all_pass(),
    )
    .unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert_eq!(cap_cards(&repo), 0);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn run_and_resume_take_max_usd_and_refuse_a_value_that_is_not_a_cap() {
    let repo = workspace("flag", "", &[("T1", &[])]);
    for cmd in ["run", "resume"] {
        for bad in ["0", "-2", "lots"] {
            let err = run_cli([cmd, "--max-usd", bad], &repo)
                .unwrap_err()
                .to_string();
            assert!(err.contains(bad) || err.contains("max_run_usd"), "{err}");
        }
        let err = run_cli([cmd, "--max-usd"], &repo).unwrap_err().to_string();
        assert!(err.contains("missing value for `--max-usd`"), "{err}");
    }
    let _ = fs::remove_dir_all(&repo);
}

// --- prism budget ----------------------------------------------------------------------------

#[test]
fn budget_set_writes_only_the_cap_and_keeps_the_rest_of_the_file() {
    let repo = workspace("set", "", &[("T1", &[])]);
    let path = repo.join("prism.config.toml");
    let marked = format!("# my own note\n{}\n# trailing note\n", config_text(&repo));
    fs::write(&path, &marked).unwrap();

    assert!(run_cli(["budget", "set", "25"], &repo)
        .unwrap()
        .contains("$25.00"));
    let after = config_text(&repo);
    assert!(after.contains("max_run_usd = 25.0"), "{after}");
    assert!(after.contains("# my own note") && after.contains("# trailing note"));
    assert_eq!(
        after.replace("max_run_usd = 25.0\n", ""),
        marked,
        "nothing else changed"
    );

    run_cli(["budget", "set", "unlimited"], &repo).unwrap();
    assert!(config_text(&repo).contains("max_run_usd = -1"));
    assert!(run_cli(["budget", "show"], &repo)
        .unwrap()
        .contains("unlimited"));
    run_cli(["budget", "set", "-1"], &repo).unwrap();
    assert_eq!(
        config_text(&repo).matches("max_run_usd").count(),
        1,
        "replaced, not repeated"
    );
    run_cli(["budget", "set", "7.5"], &repo).unwrap();
    assert!(run_cli(["budget", "show"], &repo)
        .unwrap()
        .contains("$7.50"));

    for bad in ["0", "-4", "abc"] {
        assert!(run_cli(["budget", "set", bad], &repo).is_err(), "{bad}");
    }
    assert!(
        config_text(&repo).contains("max_run_usd = 7.5"),
        "a refused value changes nothing"
    );
    let _ = fs::remove_dir_all(&repo);

    // A config with no [runner] table gets one.
    let repo = workspace("set-no-table", "", &[("T1", &[])]);
    let stripped = config_text(&repo).replace("[runner]", "[unrelated]");
    fs::write(repo.join("prism.config.toml"), &stripped).unwrap();
    run_cli(["budget", "set", "3"], &repo).unwrap();
    let cfg = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    assert_eq!(cfg.run_cap(), Ok(RunCap::Usd(3.0)));
    let _ = fs::remove_dir_all(&repo);
}

fn proposal(proposed: f64, high: f64) -> BudgetProposal {
    BudgetProposal {
        proposed_usd: proposed,
        low_usd: proposed / 2.0,
        high_usd: high,
        confidence: 0.6,
        rationale: "fixture".into(),
        baseline_usd: proposed,
        source: "planner".into(),
    }
}

#[test]
fn status_accepts_workspace_like_the_other_commands() {
    let repo = workspace("status-ws", "max_run_usd = -1", &chain());
    let elsewhere = std::env::temp_dir();
    let status = run_cli(
        ["status", "--workspace", repo.to_str().unwrap()],
        &elsewhere,
    )
    .unwrap();
    assert!(status.starts_with("PRISM Status"), "{status}");
    assert!(status.contains("Spend: $"), "{status}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn budget_approve_applies_the_stored_proposal_and_needs_one() {
    let repo = workspace("approve", "", &[("T1", &[])]);
    assert!(
        run_cli(["budget", "approve"], &repo).is_err(),
        "no proposal yet"
    );
    budget::store_proposal(&repo, &proposal(40.0, 70.0)).unwrap();
    assert_eq!(
        PrismConfig::load_from_file(repo.join("prism.config.toml"))
            .unwrap()
            .run_cap(),
        Ok(RunCap::Unset),
        "storing a proposal sets nothing"
    );
    let shown = run_cli(["budget", "show"], &repo).unwrap();
    assert!(
        shown.contains("Proposed by the planner: $40.00") && shown.contains("60%"),
        "{shown}"
    );
    run_cli(["budget", "approve"], &repo).unwrap();
    assert_eq!(budget::current_cap(&repo), Ok(RunCap::Usd(40.0)));
    // An edited amount.
    run_cli(["budget", "approve", "55"], &repo).unwrap();
    assert_eq!(budget::current_cap(&repo), Ok(RunCap::Usd(55.0)));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn budget_raise_lifts_a_reached_cap_to_the_proposals_high_or_spent_times_1_25_and_resume_continues()
{
    let repo = workspace("raise", "max_run_usd = 0.45", &chain());
    budget::store_proposal(&repo, &proposal(40.0, 70.0)).unwrap();
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Paused);
    let view = budget::view(&repo);
    assert!(view.paused_at_cap);
    assert_eq!(
        view.raise_to_usd, 70.0,
        "the proposal's high end is larger than spent x 1.25"
    );
    run_cli(["budget", "raise"], &repo).unwrap();
    assert_eq!(budget::current_cap(&repo), Ok(RunCap::Usd(70.0)));
    let finished =
        run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        finished.status,
        RunStatus::Completed,
        "{:#?}",
        finished.events
    );
    let _ = fs::remove_dir_all(&repo);

    // Without a proposal: spent x 1.25 (here $0.60 -> $0.75, rounded up to $1.00).
    let repo = workspace("raise-spent", "max_run_usd = 0.45", &chain());
    run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(budget::raise_target(&repo), 1.0);
    run_cli(["budget", "raise"], &repo).unwrap();
    assert_eq!(budget::current_cap(&repo), Ok(RunCap::Usd(1.0)));
    let _ = fs::remove_dir_all(&repo);
}

// --- requests --------------------------------------------------------------------------------

#[test]
fn an_agent_request_leaves_the_cap_unchanged_until_a_person_approves_it() {
    let repo = workspace("request", "max_run_usd = 5.0", &[("T1", &[])]);
    let before = config_text(&repo);

    // The agent path: the library call and the CLI an agent can run.
    let asked =
        budget::file_request(&repo, 20.0, "the OCR slices need more retries", "implement").unwrap();
    run_cli(
        [
            "budget",
            "request",
            "-1",
            "--reason",
            "planner wants room",
            "--by",
            "planner",
        ],
        &repo,
    )
    .unwrap();
    assert!(
        run_cli(["budget", "request", "9"], &repo).is_err(),
        "a reason is required"
    );
    assert!(budget::file_request(&repo, 0.0, "x", "implement").is_err());

    assert_eq!(
        config_text(&repo),
        before,
        "max_run_usd is untouched by a request"
    );
    assert_eq!(budget::current_cap(&repo), Ok(RunCap::Usd(5.0)));
    let view = budget::view(&repo);
    assert_eq!(view.requests.len(), 2);
    assert_eq!(view.requests[0].requested_by, "implement");
    assert_eq!(view.requests[0].status, RequestStatus::Pending);
    let card = read_board(&repo)
        .unwrap()
        .into_iter()
        .find(|e| e.meta_str("outcome") == Some("budget_request"))
        .expect("a card on the board");
    assert!(
        card.body
            .contains("Nothing changes until a person approves"),
        "{}",
        card.body
    );

    // A run that goes by with requests open does not apply them either.
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert!(matches!(
        done.status,
        RunStatus::Completed | RunStatus::Paused
    ));
    assert_eq!(budget::current_cap(&repo), Ok(RunCap::Usd(5.0)));

    // Person: Edit (approve with another amount), then Decline the other.
    run_cli(["budget", "approve", &asked.id, "30"], &repo).unwrap();
    assert_eq!(budget::current_cap(&repo), Ok(RunCap::Usd(30.0)));
    assert!(
        run_cli(["budget", "approve", &asked.id], &repo).is_err(),
        "answered once"
    );
    run_cli(["budget", "decline", "BR-2"], &repo).unwrap();
    assert_eq!(
        budget::current_cap(&repo),
        Ok(RunCap::Usd(30.0)),
        "decline changes nothing"
    );
    assert!(budget::view(&repo).requests.is_empty());
    let _ = fs::remove_dir_all(&repo);
}

// --- estimate --------------------------------------------------------------------------------

fn fixture_dag(repo: &Path, kinds: &[TicketKind]) -> TicketDag {
    let ids: Vec<String> = (1..=kinds.len()).map(|i| format!("T{i}")).collect();
    let tickets: Vec<(&str, &[&str])> = ids.iter().map(|id| (id.as_str(), &[][..])).collect();
    write_dag(repo, "implement", &tickets, Some("m1"));
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&path).unwrap();
    for (ticket, kind) in dag.tickets.iter_mut().zip(kinds) {
        ticket.kind = *kind;
    }
    dag.save_to_file(&path).unwrap();
    dag
}

#[test]
fn the_baseline_prices_the_plan_by_kind_from_the_built_in_defaults_when_there_is_no_history() {
    let repo = workspace("est-defaults", "", &[("T1", &[])]);
    let kinds = [
        TicketKind::Skeleton,
        TicketKind::Component,
        TicketKind::Component,
        TicketKind::Integration,
        TicketKind::Vertical,
    ];
    let dag = fixture_dag(&repo, &kinds);
    assert!(
        !repo.join(budget::DEFAULTS_REL).exists(),
        "estimating writes nothing"
    );
    let defaults = Defaults::load(&repo);
    let e = budget::baseline_estimate(&repo, &dag, &defaults);
    assert_eq!(e.source, "defaults");
    assert_eq!(e.history_tickets, 0);
    assert_eq!(e.confidence, 0.35);
    // tickets 0.29 + 2 x 0.27 + 0.59 + 0.41 = 1.83; planner 5 x 0.046 = 0.23; one milestone
    // check 0.10; acceptance for one area (the milestone) 1.07 / 2 x 1.5 = 0.80 (above the 0.50
    // floor); rework 10% of the tickets 0.183.
    assert_eq!(e.total_usd, 3.15, "{e:#?}");
    assert_eq!(e.low_usd, 2.2);
    assert_eq!(e.high_usd, 5.03);
    assert_eq!(
        e.proposed_usd, 4.0,
        "the estimate plus headroom, rounded up"
    );
    let comp = e.lines.iter().find(|l| l.item == "component").unwrap();
    assert_eq!((comp.count, comp.each_usd, comp.usd), (2, 0.27, 0.54));

    // The averages are editable data: change the file and the estimate follows.
    budget::ensure_defaults_file(&repo);
    let text = fs::read_to_string(repo.join(budget::DEFAULTS_REL)).unwrap();
    fs::write(
        repo.join(budget::DEFAULTS_REL),
        text.replace("acceptance_floor_usd = 0.50", "acceptance_floor_usd = 5.0"),
    )
    .unwrap();
    let cheaper = budget::baseline_estimate(&repo, &dag, &Defaults::load(&repo));
    assert!(
        (cheaper.total_usd - e.total_usd - 4.2).abs() < 0.05,
        "{cheaper:#?}"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn acceptance_scales_with_the_capability_areas_and_costs_more_on_an_opus_class_reviewer() {
    let repo = workspace("est-areas", "", &[("T1", &[])]);
    let dag = fixture_dag(&repo, &[TicketKind::Component]);
    let defaults = Defaults::load(&repo);
    let acceptance = |areas: Option<usize>| {
        budget::baseline_estimate_with_areas(&repo, &dag, &defaults, areas)
            .lines
            .into_iter()
            .find(|l| l.item == "acceptance")
            .map(|l| (l.count, l.each_usd * l.count as f64))
            .unwrap()
    };
    // 17 areas on the default (Sonnet-class) reviewer: 17 x 1.07 / 2 x 1.5.
    let (count, usd) = acceptance(Some(17));
    assert_eq!(count, 17);
    assert!((usd - 13.64).abs() < 0.2, "{usd}");
    // Two areas cost less, and one area costs 1.07 / 2 x 1.5 (the floor is covered above).
    assert!(acceptance(Some(2)).1 < usd / 4.0);
    assert!((acceptance(Some(1)).1 - 0.80).abs() < 0.02);
    // An Opus-class acceptance model applies the ratio back: 17 x 1.07 x 1.5.
    let text = config_text(&repo);
    fs::write(
        repo.join("prism.config.toml"),
        text.replace(
            "[acceptance]",
            "[acceptance]
model = \"claude-opus-5-5\"",
        ),
    )
    .unwrap();
    let (_, opus) = acceptance(Some(17));
    assert!((opus - 27.3).abs() < 0.5, "{opus}");
    assert!((opus / usd - 2.0).abs() < 0.1);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn the_baseline_uses_the_workspaces_own_history_when_it_has_enough_verified_tickets() {
    let repo = workspace("est-history", "max_run_usd = -1", &chain());
    // Three dispatches per ticket at $0.10: a ticket costs $0.30 here, whatever its kind.
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();

    // Below the file's threshold the history is ignored; lower the threshold and it counts.
    let mut defaults = Defaults::load(&repo);
    let ignored = budget::baseline_estimate(&repo, &dag, &defaults);
    assert_eq!(
        ignored.source, "defaults",
        "4 verified tickets < the default minimum of 5"
    );
    budget::ensure_defaults_file(&repo);
    let text = fs::read_to_string(repo.join(budget::DEFAULTS_REL)).unwrap();
    fs::write(
        repo.join(budget::DEFAULTS_REL),
        text.replace("min_verified_tickets = 5", "min_verified_tickets = 3"),
    )
    .unwrap();
    defaults = Defaults::load(&repo);
    let e = budget::baseline_estimate(&repo, &dag, &defaults);
    assert_eq!(e.source, "history");
    assert_eq!(e.history_tickets, 4);
    let spent = budget::spent_usd(&repo);
    assert!(spent > 0.0);
    // The per-slice price now comes from what the run really spent on the 4 tickets.
    let slices: f64 = e
        .lines
        .iter()
        .filter(|l| l.is_slices())
        .map(|l| l.usd)
        .sum();
    let real_ticket_cost: f64 = done
        .usage_by_role
        .iter()
        .filter(|(r, _)| !["planner", "milestone_e2e", "acceptance"].contains(&r.as_str()))
        .map(|(_, u)| u.cost_micro_usd as f64 / 1e6)
        .sum();
    assert!(
        (slices - real_ticket_cost).abs() < 0.05,
        "{slices} vs {real_ticket_cost}"
    );
    // Confidence grew with the history: 0.35 + (0.85 - 0.35) x 4/60.
    assert!((e.confidence - 0.38).abs() < 0.01, "{}", e.confidence);
    let _ = fs::remove_dir_all(&repo);
}

// --- planner proposal ------------------------------------------------------------------------

#[test]
fn the_planners_budget_is_validated_and_the_baseline_stands_in_when_it_is_missing_or_unsound() {
    let repo = workspace("proposal", "", &[("T1", &[])]);
    let dag = fixture_dag(&repo, &[TicketKind::Component; 10]);
    let defaults = Defaults::load(&repo);
    let base = budget::baseline_estimate(&repo, &dag, &defaults);
    let good = serde_json::json!({
        "proposed_usd": base.proposed_usd, "low_usd": base.low_usd, "high_usd": base.high_usd,
        "confidence": 0.7, "rationale": "UI heavy; unknown OCR runtime"
    });
    let p = budget::resolve_proposal(&base, &defaults, Some(&good));
    assert_eq!(p.source, "planner");
    assert_eq!(p.confidence, 0.7);
    assert_eq!(p.rationale, "UI heavy; unknown OCR runtime");
    assert!(p.low_usd <= p.proposed_usd && p.proposed_usd <= p.high_usd);

    // Numbers as strings are read; a missing range is derived from the proposal.
    let loose =
        serde_json::json!({"proposed_usd": format!("{}", base.proposed_usd), "confidence": 0.5});
    let p = budget::resolve_proposal(&base, &defaults, Some(&loose));
    assert_eq!(p.source, "planner");
    assert!(p.low_usd < p.proposed_usd && p.proposed_usd < p.high_usd);

    // Missing, or unsound in any way: the baseline, with the confidence the history allowed.
    let unsound = [
        serde_json::json!({"proposed_usd": 30.0, "low_usd": 40.0, "high_usd": 50.0, "confidence": 0.5}),
        serde_json::json!({"proposed_usd": 30.0, "low_usd": 20.0, "high_usd": 25.0, "confidence": 0.5}),
        serde_json::json!({"proposed_usd": 30.0, "low_usd": 20.0, "high_usd": 50.0, "confidence": 1.5}),
        serde_json::json!({"proposed_usd": -3.0, "low_usd": -4.0, "high_usd": 5.0, "confidence": 0.5}),
        serde_json::json!({"proposed_usd": 0.0, "confidence": 0.5}),
        serde_json::json!({"proposed_usd": 100000.0, "confidence": 0.5}),
        serde_json::json!({"proposed_usd": 0.01, "confidence": 0.5}),
        serde_json::json!({"rationale": "no numbers"}),
        serde_json::json!("nonsense"),
    ];
    let missing = std::iter::once(None).chain(unsound.iter().map(Some));
    for reply in missing {
        let p = budget::resolve_proposal(&base, &defaults, reply);
        assert_eq!(p.source, "baseline", "{reply:?}");
        assert_eq!(p.proposed_usd, base.proposed_usd);
        assert_eq!(p.low_usd, base.low_usd);
        assert_eq!(p.confidence, base.confidence);
        assert!(p.high_usd >= p.proposed_usd);
        assert!(!p.rationale.is_empty());
    }
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn each_ticket_sums_the_cost_of_its_own_dispatches_and_status_lists_it() {
    let repo = workspace(
        "per-ticket",
        "max_run_usd = -1",
        &[("T1", &[]), ("T2", &["T1"])],
    );
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    let t1 = done.tickets["T1"].cost_micro_usd;
    let t2 = done.tickets["T2"].cost_micro_usd;
    assert!(
        t1 > 0 && t1.is_multiple_of(DISPATCH_MICRO_USD),
        "T1 cost {t1}"
    );
    assert_eq!(t1, t2, "the same steps cost the same");
    let all: u64 = done.usage_by_model.values().map(|u| u.cost_micro_usd).sum();
    // The rest is the milestone check, which belongs to no ticket.
    assert!(
        t1 + t2 <= all && all - (t1 + t2) <= 2 * DISPATCH_MICRO_USD,
        "{t1} {t2} {all}"
    );
    let status = run_cli(["status"], &repo).unwrap();
    assert!(
        status.contains("Cost per ticket:")
            && status.contains(&format!("T1: ${:.2}", t1 as f64 / 1e6)),
        "{status}"
    );
    let _ = fs::remove_dir_all(&repo);
}

use phase4_support::tempdir;
