//! Model prices in the budget estimate, the `prism pricing` and `prism budget on|off` commands,
//! and `[budget] enabled = false` (no cap, no pause, no cards, no prices; spend still recorded).
//! No network: the prices are an excerpt of the models.dev table.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::budget::{self, Defaults};
use prism_core::cli::run_cli;
use prism_core::pricing::{
    clear_override, parse_models_dev, parse_overrides, set_override, Origin, OverrideEntry,
    Overrides, PriceBook,
};
use prism_core::{
    load_run_state, read_board, run_orchestrator, PrismConfig, RunStatus, TicketDag, TicketKind,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const FIXTURE: &str = include_str!("data/models_dev_excerpt.json");

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/models_dev_excerpt.json")
}

/// The user cache folder of this test process: a scratch folder, never the real one.
fn isolate_cache() {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let d = tempdir::registered(format!("prism-pricing-cache-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        d
    });
    std::env::set_var("PRISM_CACHE_DIR", dir);
    std::env::set_var("PRISM_PRICING_OFFLINE", "1");
}

fn harness() -> FakeHarness {
    FakeHarness::always_advance("opencode").with_cost_micro_usd(100_000)
}

fn workspace(tag: &str, runner: &str, extra: &str, tickets: &[(&str, &[&str])]) -> PathBuf {
    init_workspace(
        tag,
        &Cfg {
            runner,
            extra,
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

fn cap_cards(repo: &Path) -> usize {
    read_board(repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("spend_cap"))
        .count()
}

fn cfg_of(repo: &Path) -> PrismConfig {
    PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap()
}

fn book(overrides: &str) -> PriceBook {
    PriceBook::from_table(
        parse_models_dev(FIXTURE).unwrap(),
        if overrides.is_empty() {
            Overrides::new()
        } else {
            prism_core::pricing::parse_overrides(overrides).unwrap()
        },
    )
}

fn roles(implement: &str, qa: &str, reviewer: &str) -> String {
    let role = |name: &str, harness: &str, model: &str| {
        format!("[roles.{name}]\nharness = \"{harness}\"\nmodel = \"{model}\"\n")
    };
    format!(
        "{}{}{}",
        role(
            "implement",
            if implement.starts_with("inkling") {
                "opencode"
            } else {
                "claude"
            },
            implement
        ),
        role("qa", "claude", qa),
        role("milestone_e2e", "claude", reviewer)
    )
}

fn dag_of(repo: &Path) -> TicketDag {
    write_dag(repo, "implement", &[("T1", &[])], Some("m1"));
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&path).unwrap();
    dag.tickets[0].kind = TicketKind::Component;
    dag.save_to_file(&path).unwrap();
    dag
}

// --- the estimate uses real prices ------------------------------------------------------------

#[test]
fn the_estimate_follows_the_configured_models_real_prices_and_keeps_the_ratio_as_the_fallback() {
    let sonnet_reviewer = roles("claude-haiku-5-5", "claude-sonnet-5-5", "claude-sonnet-5-5");
    let repo = workspace("est-prices", "", &sonnet_reviewer, &[("T1", &[])]);
    let dag = dag_of(&repo);
    let defaults = Defaults::load(&repo);
    let cfg = cfg_of(&repo);
    let est = |cfg: &PrismConfig, book: Option<&PriceBook>| {
        budget::baseline_estimate_priced(&repo, &dag, &defaults, Some(17), Some(cfg), book)
    };
    let line = |e: &budget::BaselineEstimate, item: &str| {
        e.lines.iter().find(|l| l.item == item).unwrap().clone()
    };

    // No prices: the hand-written ratio (Opus seed / 2) and the built-in per-slice average.
    let plain = est(&cfg, None);
    assert_eq!(plain.price_basis, None);
    assert_eq!(line(&plain, "component").each_usd, 0.27);
    let fallback_acceptance = line(&plain, "acceptance");
    let fallback_total = fallback_acceptance.each_usd * fallback_acceptance.count as f64;
    assert!((fallback_total - 13.64).abs() < 0.2, "{fallback_total}");

    // The seed models (haiku implements, sonnet reviews) at their real prices change nothing,
    // and Sonnet is half of Opus: the same acceptance as the ratio.
    let b = book("");
    let same = est(&cfg, Some(&b));
    assert_eq!(line(&same, "component").each_usd, 0.27);
    assert!(
        same.price_basis.as_deref().unwrap().contains("models.dev") || same.price_basis.is_some()
    );
    let a = line(&same, "acceptance");
    assert!((a.each_usd * a.count as f64 - fallback_total).abs() < 0.1);

    // Opus doing the slices costs what its price says: (8 + 8) / (0.2 + 4) = 3.81x.
    let opus_cfg = {
        let r = workspace(
            "est-opus",
            "",
            &roles("claude-opus-5-5", "claude-opus-5-5", "claude-sonnet-5-5"),
            &[("T1", &[])],
        );
        let c = cfg_of(&r);
        let _ = fs::remove_dir_all(&r);
        c
    };
    let opus = est(&opus_cfg, Some(&b));
    let scale = line(&opus, "component").each_usd / 0.27;
    assert!((scale - 3.81).abs() < 0.05, "{scale}");
    assert!(opus.total_usd > same.total_usd);
    assert!(opus.price_basis.as_deref().unwrap().contains("3.81x"));

    // The acceptance reviewer's real price replaces the ratio: Sonnet at an overridden $3/$15
    // is 0.75 of Opus ($4/$20), not 0.5.
    let pricier = book("[anthropic.\"claude-sonnet-5-5\"]\ninput = 3.0\noutput = 15.0\n");
    let reviewed = est(&cfg, Some(&pricier));
    let a = line(&reviewed, "acceptance");
    assert!((a.each_usd * a.count as f64 - 20.46).abs() < 0.3, "{a:?}");

    // A local model cannot be priced: the slices keep the built-in averages.
    let local = {
        let r = workspace(
            "est-local",
            "",
            &roles("inkling-2-mini", "claude-sonnet-5-5", "claude-sonnet-5-5"),
            &[("T1", &[])],
        );
        let c = cfg_of(&r);
        let _ = fs::remove_dir_all(&r);
        c
    };
    assert_eq!(line(&est(&local, Some(&b)), "component").each_usd, 0.27);

    // No table (source none/file with nothing loaded): back to the ratio.
    let empty = PriceBook::from_table(Default::default(), Overrides::new());
    let none = est(&opus_cfg, Some(&empty));
    assert_eq!(none.total_usd, est(&opus_cfg, None).total_usd);
    assert_eq!(none.price_basis, None);

    // The projection counts only what is left of the plan.
    let p = budget::projection(&repo, &cfg, Some(&b)).unwrap();
    assert_eq!(p.remaining_slices, 1);
    assert!(p.remaining_usd > 0.0 && p.projected_total_usd >= p.remaining_usd);
    let _ = fs::remove_dir_all(&repo);
}

// --- [budget] enabled = false -----------------------------------------------------------------

#[test]
fn with_cost_tracking_off_nothing_is_capped_asked_or_shown_but_spend_is_still_recorded() {
    isolate_cache();
    // A cap that would stop the run after two dispatches ($0.10 each).
    let repo = workspace("off-run", "max_run_usd = 0.15", "", &chain());
    run_cli(["budget", "off"], &repo).unwrap();
    let text = fs::read_to_string(repo.join("prism.config.toml")).unwrap();
    assert!(text.contains("[budget]\nenabled = false"), "{text}");
    assert!(
        text.contains("max_run_usd = 0.15"),
        "the cap itself is kept: {text}"
    );
    assert!(!cfg_of(&repo).budget_enabled());
    assert_eq!(cfg_of(&repo).runner_config().max_run_usd, None);

    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert_eq!(cap_cards(&repo), 0);
    // Recorded quietly: the run state has the spend.
    let spent = budget::spent_usd(&repo);
    assert!(spent > 0.15, "{spent}");

    // No Spend line, no cap card, no requests, no estimate, no prices.
    let status = run_cli(["status"], &repo).unwrap();
    assert!(!status.contains("Spend:"), "{status}");
    let shown = run_cli(["budget", "show"], &repo).unwrap();
    assert!(shown.contains("off"), "{shown}");
    let view = budget::view(&repo);
    assert!(!view.enabled && view.requests.is_empty() && view.proposal.is_none());
    assert!(!view.paused_at_cap);
    let err = budget::file_request(&repo, 50.0, "needs more", "implement").unwrap_err();
    assert!(err.contains("off"), "{err}");
    assert!(budget::load_state(&repo).requests.is_empty());
    assert!(run_cli(["budget", "request", "50", "--reason", "x"], &repo).is_err());
    assert!(run_cli(["budget", "estimate"], &repo)
        .unwrap_err()
        .to_string()
        .contains("off"));
    assert!(run_cli(["pricing", "refresh"], &repo)
        .unwrap_err()
        .to_string()
        .contains("off"));
    let prices = run_cli(["pricing", "show"], &repo).unwrap();
    assert!(prices.contains("off"), "{prices}");
    assert!(budget::projection(&repo, &cfg_of(&repo), None).is_none());

    // Turning it back on shows the history and enforces the cap again.
    run_cli(["budget", "on"], &repo).unwrap();
    assert!(cfg_of(&repo).budget_enabled());
    let view = budget::view(&repo);
    assert!(view.enabled);
    assert!((view.spent_usd - (spent * 100.0).round() / 100.0).abs() < 0.011);
    assert!(run_cli(["status"], &repo).unwrap().contains("Spend: $"));
    assert_eq!(
        load_run_state(&repo).unwrap().unwrap().status,
        RunStatus::Completed
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn the_same_run_with_cost_tracking_on_does_pause_at_the_cap() {
    let repo = workspace("on-run", "max_run_usd = 0.15", "", &chain());
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Paused, "{:#?}", done.events);
    assert_eq!(cap_cards(&repo), 1);
    // Switching off lets the paused run continue to the end.
    run_cli(["budget", "off"], &repo).unwrap();
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert!(!budget::view(&repo).paused_at_cap);
    let _ = fs::remove_dir_all(&repo);
}

// --- the commands -------------------------------------------------------------------------------

#[test]
fn pricing_source_refresh_and_show_work_from_a_url_file_without_the_network() {
    isolate_cache();
    let repo = workspace("cli", "", "", &[("T1", &[])]);
    let url = fixture_path().display().to_string();

    // A bad source and a url source without a url are refused.
    assert!(run_cli(["pricing", "source", "nonsense"], &repo).is_err());
    assert!(run_cli(["pricing", "source", "url"], &repo).is_err());

    let out = run_cli(["pricing", "source", "url", &url], &repo).unwrap();
    assert!(out.contains("url"), "{out}");
    let text = fs::read_to_string(repo.join("prism.config.toml")).unwrap();
    assert!(
        text.contains("[pricing]") && text.contains("source = \"url\""),
        "{text}"
    );
    let cfg = cfg_of(&repo);
    assert_eq!(
        cfg.pricing_config().source,
        prism_core::config::PricingSource::Url
    );
    assert_eq!(cfg.pricing_config().url.as_deref(), Some(url.as_str()));

    let refreshed = run_cli(["pricing", "refresh"], &repo).unwrap();
    assert!(
        refreshed.contains("Source: url") && refreshed.contains("Models in the table: 15"),
        "{refreshed}"
    );
    // Prices per model, from the cache (the process is offline).
    let opus = run_cli(["pricing", "show", "claude:claude-opus-5-5"], &repo).unwrap();
    assert!(
        opus.contains("$4.00 in / $20.00 out") && opus.contains("cache read $0.20"),
        "{opus}"
    );
    let haiku = run_cli(["pricing", "show", "claude:claude-haiku-5-5"], &repo).unwrap();
    assert!(
        haiku.contains("over 100k context $0.50 in / $2.50 out"),
        "{haiku}"
    );
    let regional = run_cli(
        ["pricing", "show", "claude:us.anthropic.claude-sonnet-5-5"],
        &repo,
    )
    .unwrap();
    assert!(
        regional.contains("amazon-bedrock") && regional.contains("$2.20 in / $11.00 out"),
        "{regional}"
    );
    let global = run_cli(
        [
            "pricing",
            "show",
            "claude:global.anthropic.claude-sonnet-5-5",
        ],
        &repo,
    )
    .unwrap();
    assert!(global.contains("$2.00 in / $10.00 out"), "{global}");
    let local = run_cli(["pricing", "show", "opencode:inkling-2-mini"], &repo).unwrap();
    assert!(local.contains("no price"), "{local}");
    // The roles of the project, with prices where known.
    let all = run_cli(["pricing", "show"], &repo).unwrap();
    assert!(
        all.contains("PRISM Pricing") && all.contains("implement ("),
        "{all}"
    );

    // An override file wins for any source.
    fs::write(
        repo.join(".prism/pricing.toml"),
        "[anthropic.\"claude-opus-5-5\"]\ninput = 1.0\noutput = 5.0\n[local.\"inkling-2-mini\"]\ninput = 0.1\noutput = 0.2\n",
    )
    .unwrap();
    let o = run_cli(["pricing", "show", "claude:claude-opus-5-5"], &repo).unwrap();
    assert!(
        o.contains("$1.00 in / $5.00 out") && o.contains("override"),
        "{o}"
    );
    let l = run_cli(["pricing", "show", "opencode:inkling-2-mini"], &repo).unwrap();
    assert!(l.contains("$0.10 in / $0.20 out"), "{l}");

    // `file` and `none` use no table; only the overrides.
    for source in ["file", "none"] {
        run_cli(["pricing", "source", source], &repo).unwrap();
        let s = run_cli(["pricing", "show", "claude:claude-sonnet-5-5"], &repo).unwrap();
        assert!(s.contains("no price"), "{source}: {s}");
        let o = run_cli(["pricing", "show", "claude:claude-opus-5-5"], &repo).unwrap();
        assert!(o.contains("$1.00 in / $5.00 out"), "{source}: {o}");
    }
    // Going back to models.dev while offline and with nothing cached for it: a note, not a crash.
    run_cli(["pricing", "source", "models.dev"], &repo).unwrap();
    let back = run_cli(["pricing", "show"], &repo).unwrap();
    assert!(back.contains("Source: models.dev"), "{back}");
    assert!(
        run_cli(["pricing", "refresh"], &repo).is_err(),
        "offline refresh says so"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn the_budget_estimate_command_prints_the_real_prices_it_used() {
    isolate_cache();
    let repo = workspace(
        "cli-est",
        "",
        &roles("claude-opus-5-5", "claude-opus-5-5", "claude-sonnet-5-5"),
        &[("T1", &[])],
    );
    dag_of(&repo);
    let url = fixture_path().display().to_string();
    run_cli(["pricing", "source", "url", &url], &repo).unwrap();
    run_cli(["pricing", "refresh"], &repo).unwrap();
    let out = run_cli(["budget", "estimate"], &repo).unwrap();
    assert!(
        out.contains("Real model prices used") && out.contains("3.81x"),
        "{out}"
    );
    let _ = fs::remove_dir_all(&repo);
}

use phase4_support::tempdir;

#[test]
fn typed_prices_round_trip_through_the_pricing_file() {
    let ws = tempdir::registered(format!("prism-typed-prices-{}", std::process::id()));
    let _ = fs::remove_dir_all(&ws);
    fs::create_dir_all(&ws).unwrap();
    let read = |ws: &Path| {
        parse_overrides(&fs::read_to_string(ws.join(".prism/pricing.toml")).unwrap()).unwrap()
    };
    let entry = |i: f64, o: f64, cr: Option<f64>| OverrideEntry {
        input: Some(i),
        output: Some(o),
        cache_read: cr,
        cache_write: None,
    };
    set_override(
        &ws,
        "claude",
        "claude-opus-5-5",
        entry(3.0, 15.0, Some(0.3)),
    )
    .unwrap();
    set_override(
        &ws,
        "opencode",
        "my local/model \"x\"",
        entry(0.05, 0.1, None),
    )
    .unwrap();
    let o = read(&ws);
    assert_eq!(
        o["anthropic"]["claude-opus-5-5"],
        entry(3.0, 15.0, Some(0.3))
    );
    assert_eq!(o["my local"]["model \"x\""], entry(0.05, 0.1, None));
    // The loader prices a model from the file.
    let book = PriceBook::from_table(parse_models_dev(FIXTURE).unwrap(), o);
    let l = book.lookup("claude", "claude-opus-5-5").unwrap();
    assert_eq!(
        (l.origin, l.price.input, l.price.cache_read),
        (Origin::Override, 3.0, 0.3)
    );
    // Typing again replaces; a model nobody maps goes under `custom`.
    set_override(&ws, "claude", "claude-opus-5-5", entry(1.0, 2.0, None)).unwrap();
    set_override(&ws, "", "inkling", entry(0.5, 0.6, None)).unwrap();
    let o = read(&ws);
    assert_eq!(o["anthropic"]["claude-opus-5-5"], entry(1.0, 2.0, None));
    assert_eq!(o["custom"]["inkling"], entry(0.5, 0.6, None));
    // Clear removes just that entry.
    clear_override(&ws, "claude", "claude-opus-5-5").unwrap();
    let o = read(&ws);
    assert!(!o.contains_key("anthropic"));
    assert!(o.contains_key("custom"));
    // Bad numbers write nothing.
    assert!(set_override(&ws, "claude", "m", entry(-1.0, 2.0, None)).is_err());
    assert!(set_override(&ws, "claude", "m", entry(f64::NAN, 2.0, None)).is_err());
    assert!(set_override(&ws, "claude", "m", OverrideEntry::default()).is_err());
    assert!(set_override(&ws, "claude", " ", entry(1.0, 2.0, None)).is_err());
    assert_eq!(read(&ws).len(), 2);
}
