//! Release acceptance: when the final milestone passes the run does not complete. PRISM checks a
//! clean checkout itself (build, every gate command, the whole end-to-end suite), the acceptance
//! reviewer walks through the real product, and the issues go to the planner until none that
//! matter are left. Fakes only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::{
    approve_acceptance, load_run_state, read_board, run_orchestrator_with_registry,
    AcceptancePhase, CommandExecutionLog, CommandRunner, HarnessInvocation, RunState, RunStatus,
    TicketDag, TicketStatus,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const ROLE: &str = "[roles.high_stakes_review]\nharness = \"claude\"\nmodel = \"hs-model\"\n";

/// The implementation flow with a build and a test command at the QA step.
const STATES: &str = r#"
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement + E2E tests"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/qa.md"
required_commands = ["npm run build", "npm test"]

[[state_machines.implementation.states]]
id = "vision_e2e"
role = "milestone_e2e"
label = "Milestone E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"#;

fn acceptance_section(extra: &str) -> String {
    format!("{ROLE}\n[acceptance]\n{extra}\n")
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

fn workspace(tag: &str, acceptance: &str, runner: &str) -> PathBuf {
    isolate_pricing();
    let extra = acceptance_section(acceptance);
    init_workspace(
        tag,
        &Cfg {
            extra: &extra,
            runner,
            states: STATES,
            ..Cfg::default()
        },
        "implement",
        &[("T1", &[])],
        Some("m1"),
    )
}

fn dag_of(repo: &Path) -> TicketDag {
    TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap()
}

fn tags(repo: &Path, pattern: &str) -> Vec<String> {
    run_git(repo, &["tag", "--list", pattern])
        .lines()
        .map(str::to_string)
        .collect()
}

fn fenced(value: serde_json::Value) -> String {
    format!(
        "Walked through the product.\n```json\n{}\n```\n",
        serde_json::to_string_pretty(&value).unwrap()
    )
}

fn area(name: &str, status: &str) -> serde_json::Value {
    let shot = format!("{}.png", name.to_lowercase().replace(' ', "-"));
    serde_json::json!({
        "name": name, "status": status, "screenshot": shot,
        "check": "pdfinfo: 3 pages", "notes": ""
    })
}

fn issue(id: &str, severity: &str, area_name: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "title": format!("{id} is broken"), "severity": severity, "area": area_name,
        "repro_steps": ["Open the app", "Press the button"],
        "expected": "the file is exported", "actual": "nothing happens",
        "evidence": "export.png", "suspected_files": ["src/export.rs"]
    })
}

/// A valid report: the areas, the percent, the issues and the verdicts on the earlier issues.
fn report(
    percent: u32,
    areas: &[(&str, &str)],
    issues: Vec<serde_json::Value>,
    previous: &[(&str, &str)],
) -> serde_json::Value {
    serde_json::json!({"acceptance": {
        "launch": "npm start",
        "works_for_user_percent": percent,
        "areas": areas.iter().map(|(n, s)| area(n, s)).collect::<Vec<_>>(),
        "previous": previous.iter().map(|(id, s)| serde_json::json!({"id": id, "status": s})).collect::<Vec<_>>(),
        "issues": issues,
        "unverified": ["printing needs a printer"]
    }})
}

/// What the reviewer prints for round N; saves a screenshot per area first.
type ReportFn = Box<dyn Fn(u32) -> Option<serde_json::Value> + Send + Sync>;
type Reports = Arc<Mutex<Vec<ReportFn>>>;

fn save_screens(inv: &HarnessInvocation, value: &serde_json::Value) {
    let dir = PathBuf::from(env_val(inv, "PRISM_ACCEPTANCE_SHOTS"));
    std::fs::create_dir_all(&dir).unwrap();
    for a in value["acceptance"]["areas"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(name) = a["screenshot"].as_str() {
            std::fs::write(dir.join(name), b"png").unwrap();
        }
    }
}

/// Every acceptance template rendered during the run (the walkthrough, the correction, the card
/// of a failed round) had all its placeholders supplied.
fn no_unknown_placeholders(state: &RunState) {
    let bad: Vec<&str> = state
        .events
        .iter()
        .map(|e| e.message.as_str())
        .filter(|m| m.contains("{{") && m.contains("}}"))
        .collect();
    assert!(bad.is_empty(), "unknown placeholders: {bad:#?}");
}

struct Run {
    state: RunState,
    registry: FakeRegistry,
    /// Prompts of the acceptance walkthroughs, in order.
    walkthroughs: Vec<String>,
    /// Planner dispatches: (subject, prompt).
    planner: Vec<(String, String)>,
}

/// Plans the planner returns: a fix ticket that names every issue id of its prompt.
fn planner_reply(inv: &HarnessInvocation, counter: &Mutex<usize>) -> String {
    let n = {
        let mut n = counter.lock().unwrap();
        *n += 1;
        *n
    };
    let ids: Vec<String> = inv
        .prompt
        .lines()
        .filter_map(|l| l.trim().strip_prefix("- "))
        .filter_map(|rest| {
            let id = rest.split_whitespace().next()?;
            (rest.contains(" [") && (id.starts_with("A-") || id.starts_with("D-")))
                .then(|| id.to_string())
        })
        .collect();
    let ticket = serde_json::json!({
        "id": format!("FIX{n}"), "title": format!("Fix {}", ids.join(" ")),
        "description": format!("Fix the acceptance issues {}", ids.join(", ")),
        "acceptance_criteria": ["the user can complete the flow in the running app"],
        "owned_paths": ["src/"], "layers_impacted": ["Core", "CLI"]
    });
    format!(
        "```json\n{}\n```\n",
        serde_json::json!({"rationale": "fix them", "actions": [
            {"action": "add_tickets", "milestone_id": "m1", "tickets": [ticket]}
        ]})
    )
}

type FailFn = Box<dyn Fn(&str, usize) -> bool + Send + Sync>;

/// A command runner that fails chosen commands inside the acceptance checkout only.
struct Commands {
    fail_in_acceptance: FailFn,
    seen: Mutex<Vec<(String, bool)>>,
}

impl Commands {
    fn new(fail: impl Fn(&str, usize) -> bool + Send + Sync + 'static) -> Self {
        Self {
            fail_in_acceptance: Box::new(fail),
            seen: Mutex::new(Vec::new()),
        }
    }
    fn acceptance_runs(&self, command: &str) -> usize {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, acc)| *acc && c == command)
            .count()
    }
}

impl CommandRunner for Commands {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        let in_acceptance = dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("acceptance-"));
        let nth = {
            let mut seen = self.seen.lock().unwrap();
            let nth = seen
                .iter()
                .filter(|(c, acc)| *acc == in_acceptance && c == command)
                .count();
            seen.push((command.to_string(), in_acceptance));
            nth
        };
        let fail = in_acceptance && (self.fail_in_acceptance)(command, nth);
        CommandExecutionLog {
            timed_out_after_secs: None,
            command: command.to_string(),
            exit_code: Some(i32::from(fail)),
            success: !fail,
            stdout: if command == "npm test" && !fail {
                "test result: ok. 4 passed; 0 failed; 0 ignored\n".into()
            } else {
                String::new()
            },
            stderr: if fail {
                format!("`{command}` failed in the acceptance checkout")
            } else {
                String::new()
            },
        }
    }
}

/// One whole run with a reviewer that answers round N with `reports[N-1]` (the last one repeats).
fn run_with(repo: &Path, reports: Vec<ReportFn>, commands: &Commands, max_parallel: usize) -> Run {
    run_with_during(repo, reports, commands, max_parallel, Box::new(|| {}))
}

/// Like [`run_with`], with `during` running on another thread while the run is live (a person at
/// another terminal).
fn run_with_during(
    repo: &Path,
    reports: Vec<ReportFn>,
    commands: &Commands,
    max_parallel: usize,
    during: Box<dyn FnOnce() + Send + '_>,
) -> Run {
    let reports: Reports = Arc::new(Mutex::new(reports));
    let walkthroughs: Arc<Mutex<Vec<String>>> = Arc::default();
    let planner: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let (reports_c, walks_c) = (Arc::clone(&reports), Arc::clone(&walkthroughs));
    let claude = FakeHarness::always_advance("claude").with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_EXECUTION_PHASE") != "acceptance" {
            return String::new();
        }
        walks_c.lock().unwrap().push(inv.prompt.clone());
        let round: u32 = env_val(inv, "PRISM_ACCEPTANCE_ROUND").parse().unwrap();
        let list = reports_c.lock().unwrap();
        let pick = list.get(round as usize - 1).or(list.last()).unwrap();
        match pick(round) {
            Some(value) => {
                save_screens(inv, &value);
                fenced(value)
            }
            None => "I looked at it and it seems fine.\n".to_string(),
        }
    }));
    let planner_c = Arc::clone(&planner);
    let counter = Mutex::new(0usize);
    let opencode = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                planner_c
                    .lock()
                    .unwrap()
                    .push((env_val(inv, "PRISM_PLANNER_SUBJECT"), inv.prompt.clone()));
            }
            advance("ok")
        }),
    )
    .with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        planner_reply(inv, &counter)
    }));
    let registry = FakeRegistry::default().with(claude).with(opencode);
    let state = std::thread::scope(|scope| {
        let person = scope.spawn(during);
        let state =
            run_orchestrator_with_registry(repo, &opts(max_parallel), &registry, commands).unwrap();
        person.join().unwrap();
        state
    });
    let walkthroughs = walkthroughs.lock().unwrap().clone();
    let planner = planner.lock().unwrap().clone();
    Run {
        state,
        registry,
        walkthroughs,
        planner,
    }
}

fn acceptance_dispatches(run: &Run) -> usize {
    run.registry
        .get("claude")
        .dispatches()
        .iter()
        .filter(|c| c.phase == "acceptance")
        .count()
}

fn clean_report() -> ReportFn {
    Box::new(|_| {
        Some(report(
            100,
            &[("Export", "works"), ("Open", "works")],
            vec![],
            &[],
        ))
    })
}

#[test]
fn config_defaults_and_parsing() {
    let repo = workspace(
        "acc-config",
        "mode = \"approval\"\nmax_rounds = 5\nauto_fix = \"critical\"",
        "",
    );
    let config = prism_core::PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let acc = config.acceptance_config();
    assert!(acc.enabled);
    assert_eq!(acc.mode, prism_core::AcceptanceMode::Approval);
    assert_eq!(acc.max_rounds, 5);
    assert_eq!(acc.auto_fix, prism_core::Severity::Critical);
    assert_eq!(acc.release_tag_prefix, "prism-release-");
    // A config without the section gets the defaults.
    let text = std::fs::read_to_string(repo.join("prism.config.toml")).unwrap();
    let bare = repo.join("bare.config.toml");
    let without: String = text
        .lines()
        .filter(|l| {
            !l.starts_with("mode = ")
                && !l.starts_with("max_rounds = ")
                && !l.starts_with("auto_fix = ")
                && l.trim() != "[acceptance]"
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&bare, without).unwrap();
    let default = prism_core::PrismConfig::load_from_file(&bare)
        .unwrap()
        .acceptance_config();
    assert!(default.enabled);
    assert_eq!(default.mode, prism_core::AcceptanceMode::Unattended);
    assert_eq!(default.max_rounds, 3);
    assert_eq!(default.auto_fix, prism_core::Severity::Major);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn the_last_milestone_starts_acceptance_instead_of_completing_and_a_clean_round_tags_the_release() {
    let repo = workspace("acc-clean", "", "max_replans_per_subject = 3");
    let commands = Commands::new(|_, _| false);
    let run = run_with(&repo, vec![clean_report()], &commands, 1);
    no_unknown_placeholders(&run.state);
    let state = &run.state;
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    // The milestone check came first, then exactly one walkthrough.
    assert_eq!(acceptance_dispatches(&run), 1);
    let claude = run.registry.get("claude").dispatches();
    let milestone = claude.iter().position(|c| !c.milestone.is_empty()).unwrap();
    let acceptance = claude.iter().position(|c| c.phase == "acceptance").unwrap();
    assert!(milestone < acceptance, "{claude:#?}");
    // It ran as the high-stakes role and its prompt carries the role, the spec of the task and
    // the deterministic results.
    assert_eq!(claude[acceptance].role, "high_stakes_review");
    assert_eq!(claude[acceptance].model, "hs-model");
    let prompt = &run.walkthroughs[0];
    assert!(prompt.contains("npm run build"), "{prompt}");
    assert!(prompt.contains("4 passed"), "{prompt}");
    assert!(prompt.contains("prism-evidence/round-1"), "{prompt}");
    // PRISM ran the build and the test command itself in a clean checkout.
    assert_eq!(commands.acceptance_runs("npm run build"), 1);
    assert_eq!(commands.acceptance_runs("npm test"), 1);
    // Outputs.
    let acc = state.acceptance.as_ref().unwrap();
    assert_eq!(acc.phase, AcceptancePhase::Finished);
    assert_eq!(acc.outcome.as_deref(), Some("released"));
    assert_eq!(acc.percent, Some(100));
    assert_eq!(acc.release_tag.as_deref(), Some("prism-release-v0.1.0"));
    assert_eq!(tags(&repo, "prism-release-*"), vec!["prism-release-v0.1.0"]);
    let report_md =
        std::fs::read_to_string(repo.join(".prism/acceptance/round-1/report.md")).unwrap();
    for needle in [
        "100%",
        "`npm run build`",
        "`npm test`",
        "| 4 | 0 |",
        "Capability areas",
        "| Export | works |",
        "shots/export.png",
        "pdfinfo: 3 pages",
        "Could not be verified",
        "printing needs a printer",
    ] {
        assert!(report_md.contains(needle), "{needle} in\n{report_md}");
    }
    let issues: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".prism/acceptance/round-1/issues.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(issues["round"], 1);
    assert!(issues["issues"].as_array().unwrap().is_empty());
    assert!(repo
        .join(".prism/acceptance/round-1/shots/export.png")
        .is_file());
    // The card is on the board and `prism status` shows the round and the percent.
    let board = read_board(&repo).unwrap();
    let card = board
        .iter()
        .find(|e| {
            e.subject == "acceptance:round-1" && e.meta_str("outcome") == Some("acceptance_round")
        })
        .expect("a card");
    assert!(card.body.contains("100% works for a user"), "{}", card.body);
    assert!(card.body.contains("prism-release-v0.1.0"), "{}", card.body);
    assert!(card.body.contains(".prism/acceptance/round-1/report.md"));
    let status = run_cli(["status"], &repo).unwrap();
    assert!(
        status.contains(
            "Acceptance: round 1 (finished), 100% works for a user, 0 critical / 0 major / 0 minor"
        ),
        "{status}"
    );
    let saved = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(saved.acceptance.unwrap().round, 1);
    assert!(state.usage_by_role.contains_key("acceptance"));
    let _ = std::fs::remove_dir_all(&repo);
}

/// The test projects are command-line tools; make this one a graphical app.
fn make_graphical(repo: &Path) {
    let mut dag = dag_of(repo);
    dag.domain_profile = Some("ui_ux_app".into());
    dag.save_to_file(repo.join(".prism/tickets-dag.json"))
        .unwrap();
}

#[test]
fn the_walkthrough_of_a_graphical_app_carries_the_ui_guide_and_the_phone_pass() {
    let repo = workspace("acc-ui-guide", "", "max_replans_per_subject = 3");
    make_graphical(&repo);
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    no_unknown_placeholders(&run.state);
    let prompt = &run.walkthroughs[0];
    assert!(prompt.contains("ui-guide.md"), "{prompt}");
    assert!(prompt.contains("Phone pass"), "{prompt}");
    assert!(prompt.contains("03-export-phone.png"), "{prompt}");
    assert!(prompt.contains("UI-33"), "{prompt}");
    let _ = std::fs::remove_dir_all(&repo);

    // `[design] system = "none"` takes all of it away; `phone = false` only the phone pass.
    let repo = workspace(
        "acc-ui-none",
        "\n[design]\nsystem = \"none\"",
        "max_replans_per_subject = 3",
    );
    make_graphical(&repo);
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    let prompt = &run.walkthroughs[0];
    for needle in ["ui-guide", "Phone pass", "-phone.png", "UI-33", "390 x 844"] {
        assert!(!prompt.contains(needle), "{needle}: {prompt}");
    }
    let _ = std::fs::remove_dir_all(&repo);

    let repo = workspace(
        "acc-ui-nophone",
        "\n[design]\nphone = false",
        "max_replans_per_subject = 3",
    );
    make_graphical(&repo);
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    let prompt = &run.walkthroughs[0];
    assert!(
        prompt.contains("ui-guide.md") && prompt.contains("UI-33"),
        "{prompt}"
    );
    assert!(
        !prompt.contains("390 x 844") && !prompt.contains("-phone.png"),
        "{prompt}"
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn disabled_acceptance_keeps_the_run_completing_at_the_last_milestone() {
    let repo = workspace("acc-off", "enabled = false", "max_replans_per_subject = 3");
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    assert_eq!(run.state.status, RunStatus::Completed);
    assert!(run.state.acceptance.is_none());
    assert_eq!(acceptance_dispatches(&run), 0);
    assert!(tags(&repo, "prism-release-*").is_empty());
    assert!(!repo.join(".prism/acceptance").exists());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn deterministic_failures_become_critical_issues_and_the_walkthrough_waits_for_a_working_build() {
    let repo = workspace("acc-build", "", "max_replans_per_subject = 3");
    // The build fails in the first acceptance checkout only.
    let commands = Commands::new(|command, nth| command == "npm run build" && nth == 0);
    let run = run_with(&repo, vec![clean_report()], &commands, 1);
    let state = &run.state;
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    // Round 1: no walkthrough (the build is the issue); round 2: the walkthrough, clean.
    assert_eq!(acceptance_dispatches(&run), 1);
    assert_eq!(run.walkthroughs.len(), 1);
    assert!(
        run.walkthroughs[0].contains("Release acceptance round 2 of at most 3"),
        "{}",
        run.walkthroughs[0]
    );
    let round1: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".prism/acceptance/round-1/issues.json")).unwrap(),
    )
    .unwrap();
    let first = &round1["issues"][0];
    assert_eq!(first["id"], "D-CMD-npm-run-build");
    assert_eq!(first["severity"], "critical");
    assert_eq!(first["origin"], "deterministic");
    assert!(first["actual"]
        .as_str()
        .unwrap()
        .contains("failed in the acceptance checkout"));
    assert!(round1["works_for_user_percent"].is_null());
    let report1 =
        std::fs::read_to_string(repo.join(".prism/acceptance/round-1/report.md")).unwrap();
    assert!(report1.contains("not measured"), "{report1}");
    assert!(
        report1.contains("| `npm run build` | FAILED |"),
        "{report1}"
    );
    // ONE planner subject; the fix ticket names the issue; round 2 passes and tags the release.
    assert_eq!(run.planner.len(), 1);
    assert_eq!(run.planner[0].0, "acceptance:round-1");
    assert!(run.planner[0].1.contains("D-CMD-npm-run-build"));
    let dag = dag_of(&repo);
    let fix = dag.tickets.iter().find(|t| t.id == "FIX1").unwrap();
    assert!(fix.description.contains("D-CMD-npm-run-build"));
    assert!(dag.milestones[0]
        .required_tickets
        .contains(&"FIX1".to_string()));
    assert!(state
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    let acc = state.acceptance.as_ref().unwrap();
    assert_eq!((acc.round, acc.outcome.as_deref()), (2, Some("released")));
    let report2 =
        std::fs::read_to_string(repo.join(".prism/acceptance/round-2/report.md")).unwrap();
    assert!(report2.contains("| D-CMD-npm-run-build |"), "{report2}");
    assert!(report2.contains("fixed"), "{report2}");
    assert_eq!(tags(&repo, "prism-release-*").len(), 1);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn walkthrough_issues_go_to_the_planner_as_one_subject_then_round_two_rechecks_and_releases() {
    let repo = workspace("acc-fix", "", "max_replans_per_subject = 3");
    let round1: ReportFn = Box::new(|_| {
        Some(report(
            50,
            &[
                ("Export", "broken"),
                ("Open", "partly"),
                ("Theme", "partly"),
            ],
            vec![
                issue("A-01", "critical", "Export"),
                issue("A-02", "major", "Open"),
                issue("A-03", "minor", "Theme"),
            ],
            &[],
        ))
    });
    let round2: ReportFn = Box::new(|_| {
        Some(report(
            95,
            &[("Export", "works"), ("Open", "works"), ("Theme", "partly")],
            vec![issue("A-03", "minor", "Theme")],
            &[
                ("A-01", "fixed"),
                ("A-02", "fixed"),
                ("A-03", "still_present"),
            ],
        ))
    });
    let run = run_with(&repo, vec![round1, round2], &Commands::new(|_, _| false), 1);
    no_unknown_placeholders(&run.state);
    let state = &run.state;
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    assert_eq!(acceptance_dispatches(&run), 2);
    // ONE planner subject carrying the critical and the major issue, not the minor one.
    assert_eq!(
        run.planner.len(),
        1,
        "{:?}",
        run.planner.iter().map(|p| &p.0).collect::<Vec<_>>()
    );
    let (subject, prompt) = &run.planner[0];
    assert_eq!(subject, "acceptance:round-1");
    assert!(
        prompt.contains("A-01") && prompt.contains("A-02"),
        "{prompt}"
    );
    assert!(!prompt.contains("A-03"), "minor issues are not auto-fixed");
    assert!(
        prompt.contains("Press the button"),
        "the repro steps are in the subject"
    );
    // Fix tickets ran through the normal flow before round 2.
    let dag = dag_of(&repo);
    let fix = dag
        .tickets
        .iter()
        .find(|t| t.id == "FIX1")
        .expect("fix ticket");
    assert!(fix.description.contains("A-01") && fix.description.contains("A-02"));
    assert!(state
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    let claude = run.registry.get("claude").dispatches();
    let order: Vec<(&str, &str)> = claude
        .iter()
        .map(|c| (c.phase.as_str(), c.milestone.as_str()))
        .filter(|(p, m)| *p == "acceptance" || !m.is_empty())
        .collect();
    // milestone check, round 1, milestone check again (the fixes joined it), round 2.
    assert_eq!(order.len(), 4, "{order:?}");
    assert_eq!(order[0].1, "m1");
    assert_eq!(order[1].0, "acceptance");
    assert_eq!(order[2].1, "m1");
    assert_eq!(order[3].0, "acceptance");
    // Round 2 is told what to re-check; the report shows fixed and still present.
    assert!(
        run.walkthroughs[1].contains("A-01"),
        "{}",
        run.walkthroughs[1]
    );
    assert!(run.walkthroughs[1].contains("still_present"));
    let report2 =
        std::fs::read_to_string(repo.join(".prism/acceptance/round-2/report.md")).unwrap();
    assert!(
        report2.contains("| A-01 | A-01 is broken | fixed |"),
        "{report2}"
    );
    assert!(
        report2.contains("| A-03 | A-03 is broken | still present |"),
        "{report2}"
    );
    assert!(report2.contains("Polish backlog"), "{report2}");
    // Clean of critical and major: tagged, minor listed as backlog.
    let acc = state.acceptance.as_ref().unwrap();
    assert_eq!(acc.outcome.as_deref(), Some("released"));
    assert_eq!(acc.rounds.len(), 2);
    assert_eq!(acc.rounds[0].percent, Some(50));
    assert_eq!(
        (
            acc.rounds[0].critical,
            acc.rounds[0].major,
            acc.rounds[0].minor
        ),
        (1, 1, 1)
    );
    assert_eq!(tags(&repo, "prism-release-*"), vec!["prism-release-v0.1.0"]);
    // The first round's card said what happened to the issues.
    let board = read_board(&repo).unwrap();
    let card = board
        .iter()
        .find(|e| {
            e.subject == "acceptance:round-1" && e.meta_str("outcome") == Some("acceptance_round")
        })
        .unwrap();
    assert!(card.body.contains("50% works for a user"), "{}", card.body);
    assert!(
        card.body.contains("1 critical, 1 major, 1 minor"),
        "{}",
        card.body
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_plan_that_leaves_an_issue_without_a_ticket_is_rejected_and_asked_again() {
    let repo = workspace("acc-coverage", "", "max_replans_per_subject = 3");
    let round1: ReportFn = Box::new(|_| {
        Some(report(
            60,
            &[("Export", "broken")],
            vec![issue("A-01", "major", "Export")],
            &[],
        ))
    });
    let round2: ReportFn = Box::new(|_| {
        Some(report(
            100,
            &[("Export", "works")],
            vec![],
            &[("A-01", "fixed")],
        ))
    });
    let planner_calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let calls_c = Arc::clone(&planner_calls);
    let reports: Vec<ReportFn> = vec![round1, round2];
    let reports_arc = Arc::new(Mutex::new(reports));
    let claude = FakeHarness::always_advance("claude").with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_EXECUTION_PHASE") != "acceptance" {
            return String::new();
        }
        let round: usize = env_val(inv, "PRISM_ACCEPTANCE_ROUND").parse().unwrap();
        let value = reports_arc.lock().unwrap()[round - 1](round as u32).unwrap();
        save_screens(inv, &value);
        fenced(value)
    }));
    let opencode = FakeHarness::always_advance("opencode").with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        let mut calls = calls_c.lock().unwrap();
        calls.push(inv.prompt.clone());
        // The first plan forgets to name the issue.
        let description = if calls.len() == 1 {
            "Make export work".to_string()
        } else {
            "Make export work (A-01)".to_string()
        };
        format!(
            "```json\n{}\n```\n",
            serde_json::json!({"rationale": "x", "actions": [{"action": "add_tickets", "milestone_id": "m1",
              "tickets": [{"id": "FIXX", "title": "Export", "description": description,
                "acceptance_criteria": ["export works in the running app"], "owned_paths": ["src/"],
                "layers_impacted": ["Core", "CLI"]}]}]})
        )
    }));
    let registry = FakeRegistry::default().with(claude).with(opencode);
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &Commands::new(|_, _| false))
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    let calls = planner_calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(
        calls[1].contains("no new or amended ticket names these acceptance issues: A-01"),
        "{}",
        calls[1]
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn minor_issues_alone_complete_the_run_with_a_tag_and_a_listed_backlog() {
    let repo = workspace("acc-minor", "", "max_replans_per_subject = 3");
    let only_minor: ReportFn = Box::new(|_| {
        Some(report(
            90,
            &[("Export", "works"), ("Theme", "partly")],
            vec![issue("A-07", "minor", "Theme")],
            &[],
        ))
    });
    let run = run_with(&repo, vec![only_minor], &Commands::new(|_, _| false), 1);
    assert_eq!(run.state.status, RunStatus::Completed);
    assert!(run.planner.is_empty(), "minor issues are never auto-fixed");
    assert_eq!(acceptance_dispatches(&run), 1);
    assert_eq!(tags(&repo, "prism-release-*"), vec!["prism-release-v0.1.0"]);
    let report_md =
        std::fs::read_to_string(repo.join(".prism/acceptance/round-1/report.md")).unwrap();
    assert!(report_md.contains("Polish backlog"), "{report_md}");
    assert!(
        report_md.contains("- A-07 A-07 is broken (Theme)"),
        "{report_md}"
    );
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.body.contains("polish backlog")));
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn checks_the_person_confirmed_reach_the_walkthrough_and_the_ones_they_keep_are_called_out() {
    use prism_core::decisions::{CheckSource, SpecCheck, SpecRecord};
    let repo = workspace("acc-checks", "", "");
    SpecRecord {
        checks: vec![
            SpecCheck {
                text: "Merge two files and the result has every page in order".into(),
                source: CheckSource::UserConfirmed,
                user_will_verify: false,
            },
            SpecCheck {
                text: "Open a 50-page file and page one shows in under 2 seconds".into(),
                source: CheckSource::AgentProposed,
                user_will_verify: false,
            },
            SpecCheck {
                text: "The page thumbnails look right to me".into(),
                source: CheckSource::UserConfirmed,
                user_will_verify: true,
            },
        ],
        ..SpecRecord::default()
    }
    .save(&repo)
    .unwrap();
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    assert_eq!(run.state.status, RunStatus::Completed);
    let prompt = &run.walkthroughs[0];
    assert!(prompt.contains("Exercise each one as written"), "{prompt}");
    assert!(
        prompt.contains("  - Merge two files and the result has every page in order"),
        "{prompt}"
    );
    assert!(
        prompt.contains("  - Open a 50-page file and page one shows"),
        "{prompt}"
    );
    let (exercised, kept) = prompt
        .split_once("keeps these checks for themselves")
        .unwrap();
    assert!(!exercised.contains("page thumbnails"), "{prompt}");
    assert!(
        kept.contains("  - The page thumbnails look right to me"),
        "{prompt}"
    );
    assert!(kept.contains("For the person:"), "{prompt}");
    // The report lists the person's own checks for them, outside the percentage.
    let report_md =
        std::fs::read_to_string(repo.join(".prism/acceptance/round-1/report.md")).unwrap();
    assert!(report_md.contains("## For you to check"), "{report_md}");
    assert!(
        report_md.contains("- [ ] The page thumbnails look right to me"),
        "{report_md}"
    );
    assert!(!report_md.contains("- [ ] Merge two files"), "{report_md}");

    // Without any confirmed check the walkthrough says nothing about them.
    let plain = workspace("acc-nochecks", "", "");
    let run = run_with(
        &plain,
        vec![clean_report()],
        &Commands::new(|_, _| false),
        1,
    );
    assert!(!run.walkthroughs[0].contains("Exercise each one as written"));
    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&plain);
}

#[test]
fn reaching_max_rounds_with_issues_open_completes_without_a_tag_and_with_a_card() {
    let repo = workspace("acc-max", "max_rounds = 2", "max_replans_per_subject = 3");
    let always_broken: ReportFn = Box::new(|round| {
        let previous: Vec<(&str, &str)> = if round > 1 {
            vec![("A-01", "still_present")]
        } else {
            vec![]
        };
        Some(report(
            40,
            &[("Export", "broken")],
            vec![issue("A-01", "major", "Export")],
            &previous,
        ))
    });
    let run = run_with(&repo, vec![always_broken], &Commands::new(|_, _| false), 1);
    no_unknown_placeholders(&run.state);
    let state = &run.state;
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    assert_eq!(acceptance_dispatches(&run), 2);
    assert_eq!(run.planner.len(), 1, "only round 1 goes to the planner");
    assert!(tags(&repo, "prism-release-*").is_empty());
    let acc = state.acceptance.as_ref().unwrap();
    assert_eq!(acc.outcome.as_deref(), Some("open_issues"));
    assert_eq!(acc.phase, AcceptancePhase::Finished);
    assert!(acc.release_tag.is_none());
    let board = read_board(&repo).unwrap();
    let card = board
        .iter()
        .rev()
        .find(|e| {
            e.subject == "acceptance:round-2" && e.meta_str("outcome") == Some("acceptance_round")
        })
        .unwrap();
    assert!(
        card.body.contains("accepted with open issues"),
        "{}",
        card.body
    );
    assert!(card.body.contains("A-01"), "{}", card.body);
    assert!(card.body.contains("no release tag"), "{}", card.body);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn approval_mode_waits_for_a_person_and_only_the_approved_ids_are_planned() {
    let repo = workspace(
        "acc-approval",
        "mode = \"approval\"",
        "max_replans_per_subject = 3",
    );
    let reports: Vec<ReportFn> = vec![
        Box::new(|_| {
            Some(report(
                50,
                &[("Export", "broken"), ("Open", "broken")],
                vec![
                    issue("A-01", "major", "Export"),
                    issue("A-02", "major", "Open"),
                ],
                &[],
            ))
        }),
        Box::new(|_| {
            Some(report(
                70,
                &[("Export", "broken"), ("Open", "works")],
                vec![issue("A-01", "major", "Export")],
                &[("A-01", "still_present"), ("A-02", "fixed")],
            ))
        }),
    ];
    let commands = Commands::new(|_, _| false);
    let run = run_with(&repo, reports, &commands, 1);
    no_unknown_placeholders(&run.state);
    // The run waits (ends blocked: nobody answers within the test) and nothing was planned.
    assert_eq!(
        run.state.status,
        RunStatus::Blocked,
        "{:#?}",
        run.state.events
    );
    assert!(run.planner.is_empty());
    let acc = run.state.acceptance.as_ref().unwrap();
    assert_eq!(acc.phase, AcceptancePhase::AwaitingApproval);
    assert_eq!(acc.candidates, vec!["A-01", "A-02"]);
    let board = read_board(&repo).unwrap();
    let card = board
        .iter()
        .find(|e| {
            e.subject == "acceptance:round-1" && e.meta_str("outcome") == Some("acceptance_round")
        })
        .unwrap();
    assert!(
        card.body.contains("prism acceptance approve"),
        "{}",
        card.body
    );
    assert!(
        card.body.contains("- A-01 (major, Export)"),
        "{}",
        card.body
    );
    assert!(card.body.contains("- A-02 (major, Open)"), "{}", card.body);
    let status = run_cli(["status"], &repo).unwrap();
    assert!(status.contains("awaiting_approval"), "{status}");
    assert!(status.contains("prism acceptance approve"), "{status}");

    // Unknown ids and an empty list are refused; nothing changes.
    assert!(approve_acceptance(&repo, &["Z-9".to_string()]).is_err());
    assert!(run_cli(["acceptance", "approve"], &repo).is_err());
    let saved = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(
        saved.acceptance.unwrap().phase,
        AcceptancePhase::AwaitingApproval
    );

    // The person approves A-02 only, from the terminal.
    let out = run_cli(["acceptance", "approve", "A-02"], &repo).unwrap();
    assert!(out.contains("Approved A-02"), "{out}");
    // ... and the approval is a logged event with its time.
    let approval = read_board(&repo)
        .unwrap()
        .into_iter()
        .find(|e| e.meta_str("outcome") == Some("acceptance_approved"))
        .expect("an approval event");
    assert_eq!(approval.author_role, "human");
    assert!(approval.timestamp_epoch_secs > 0);
    assert!(
        approval
            .meta_str("approved_at")
            .is_some_and(|t| t.contains("UTC") || t.contains('T')),
        "{:?}",
        approval.metadata
    );
    let run2 = run_with(
        &repo,
        vec![
            Box::new(|_| None),
            Box::new(|_| {
                Some(report(
                    70,
                    &[("Export", "broken"), ("Open", "works")],
                    vec![issue("A-01", "major", "Export")],
                    &[("A-01", "still_present"), ("A-02", "fixed")],
                ))
            }),
        ],
        &commands,
        1,
    );
    // One planner subject with A-02 only; A-01 stayed in the report.
    assert_eq!(run2.planner.len(), 1);
    let (subject, prompt) = &run2.planner[0];
    assert_eq!(subject, "acceptance:round-1");
    assert!(
        prompt.contains("A-02") && !prompt.contains("A-01 ["),
        "{prompt}"
    );
    assert!(dag_of(&repo).tickets.iter().any(|t| t.id == "FIX1"
        && t.description.contains("A-02")
        && !t.description.contains("A-01")));
    // Round 2 found A-01 still there and asks again.
    let acc2 = run2.state.acceptance.as_ref().unwrap();
    assert_eq!(acc2.round, 2);
    assert_eq!(acc2.phase, AcceptancePhase::AwaitingApproval);
    assert_eq!(run2.state.status, RunStatus::Blocked);
    // Approving everything now plans A-01 and the run then finishes clean.
    run_cli(["acceptance", "approve", "all"], &repo).unwrap();
    let run3 = run_with(
        &repo,
        vec![
            Box::new(|_| None),
            Box::new(|_| None),
            Box::new(|_| {
                Some(report(
                    100,
                    &[("Export", "works"), ("Open", "works")],
                    vec![],
                    &[("A-01", "fixed")],
                ))
            }),
        ],
        &commands,
        1,
    );
    assert_eq!(
        run3.state.status,
        RunStatus::Completed,
        "{:#?}",
        run3.state.events
    );
    assert_eq!(tags(&repo, "prism-release-*").len(), 1);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn unusable_reviewer_output_is_asked_for_once_more_then_a_person_is_asked() {
    // Garbage twice: a card, a blocked run, and a retry on the next run.
    let repo = workspace("acc-malformed", "", "max_replans_per_subject = 3");
    let garbage: ReportFn = Box::new(|_| None);
    let commands = Commands::new(|_, _| false);
    let run = run_with(&repo, vec![garbage], &commands, 1);
    assert_eq!(
        run.state.status,
        RunStatus::Blocked,
        "{:#?}",
        run.state.events
    );
    assert_eq!(acceptance_dispatches(&run), 2, "one retry, no more");
    assert!(
        run.walkthroughs[1].contains("has no JSON object with an `acceptance` key"),
        "{}",
        run.walkthroughs[1]
    );
    let acc = run.state.acceptance.as_ref().unwrap();
    assert_eq!(acc.phase, AcceptancePhase::Failed);
    assert!(tags(&repo, "prism-release-*").is_empty());
    let board = read_board(&repo).unwrap();
    assert!(
        board.iter().any(|e| e.subject == "acceptance:round-1"
            && e.meta_str("outcome") == Some("acceptance_failed")
            && e.body.contains("could not be completed")),
        "{board:#?}"
    );
    assert!(run.state.needs_human.contains_key("acceptance:round-1"));
    no_unknown_placeholders(&run.state);
    // Running again retries the same round and a good report finishes it.
    let again = run_with(&repo, vec![clean_report()], &commands, 1);
    assert_eq!(
        again.state.status,
        RunStatus::Completed,
        "{:#?}",
        again.state.events
    );
    assert_eq!(again.state.acceptance.as_ref().unwrap().round, 1);
    assert!(again.state.needs_human.is_empty());
    let _ = std::fs::remove_dir_all(&repo);

    // A broken first answer followed by a good one is accepted without a card.
    let repo = workspace("acc-retry-ok", "", "max_replans_per_subject = 3");
    let first_bad: ReportFn = {
        let calls = Mutex::new(0u32);
        Box::new(move |_| {
            let mut n = calls.lock().unwrap();
            *n += 1;
            // Round 1, first answer: an area that is not `works` and no issue for it.
            (*n > 1)
                .then(|| report(100, &[("Export", "works")], vec![], &[]))
                .or_else(|| Some(report(80, &[("Export", "broken")], vec![], &[])))
        })
    };
    let run = run_with(&repo, vec![first_bad], &Commands::new(|_, _| false), 1);
    assert_eq!(
        run.state.status,
        RunStatus::Completed,
        "{:#?}",
        run.state.events
    );
    assert_eq!(acceptance_dispatches(&run), 2);
    assert!(
        run.walkthroughs[1].contains("the area `Export` is not `works` but no issue names it"),
        "{}",
        run.walkthroughs[1]
    );
    assert!(run.state.needs_human.is_empty());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_screenshot_that_does_not_exist_is_not_evidence() {
    let repo = workspace("acc-shot", "", "max_replans_per_subject = 3");
    let calls = Arc::new(Mutex::new(0u32));
    let calls_c = Arc::clone(&calls);
    let claude = FakeHarness::always_advance("claude").with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_EXECUTION_PHASE") != "acceptance" {
            return String::new();
        }
        let value = report(100, &[("Export", "works")], vec![], &[]);
        let mut n = calls_c.lock().unwrap();
        *n += 1;
        // The first answer names a screenshot it never saved.
        if *n > 1 {
            save_screens(inv, &value);
        }
        fenced(value)
    }));
    let registry = FakeRegistry::default()
        .with(claude)
        .with(FakeHarness::always_advance("opencode"));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &Commands::new(|_, _| false))
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    assert_eq!(*calls.lock().unwrap(), 2);
    let second = registry
        .get("claude")
        .dispatches()
        .into_iter()
        .filter(|c| c.phase == "acceptance")
        .nth(1)
        .unwrap();
    assert!(
        second
            .prompt
            .contains("the screenshot `export.png` of area `Export` does not exist"),
        "{}",
        second.prompt
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn the_whole_e2e_suite_is_counted_including_a_stand_in_spec_written_before_acceptance() {
    let repo = workspace(
        "acc-standin",
        "max_rounds = 1",
        "max_replans_per_subject = 3",
    );
    // Written before the run; the merge gate (no patterns configured) never looked at it.
    std::fs::create_dir_all(repo.join("e2e")).unwrap();
    std::fs::write(
        repo.join("e2e/real.spec.ts"),
        "test('opens', async () => { await launchApp(); });\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("e2e/old.spec.ts"),
        "import { mockIPC } from '@tauri-apps/api/mocks';\ntest('exports', () => { mockIPC(() => 1); });\n",
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "specs"]);
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    assert_eq!(
        run.state.status,
        RunStatus::Completed,
        "{:#?}",
        run.state.events
    );
    let issues: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".prism/acceptance/round-1/issues.json")).unwrap(),
    )
    .unwrap();
    let standin = issues["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "D-E2E")
        .expect("the stand-in issue");
    assert_eq!(standin["severity"], "major");
    assert!(standin["actual"]
        .as_str()
        .unwrap()
        .contains("e2e/old.spec.ts"));
    assert!(!standin["actual"].as_str().unwrap().contains("real.spec.ts"));
    let report_md =
        std::fs::read_to_string(repo.join(".prism/acceptance/round-1/report.md")).unwrap();
    assert!(
        report_md.contains("2 spec files scanned in the whole suite: 1 drive the real application, 1 drive a stand-in"),
        "{report_md}"
    );
    assert!(
        report_md.contains("- `e2e/old.spec.ts`: line 1: mockIPC"),
        "{report_md}"
    );
    // The walkthrough was told too, and the major issue keeps the release from being tagged.
    assert!(
        run.walkthroughs[0].contains("1 drive a stand-in"),
        "{}",
        run.walkthroughs[0]
    );
    assert!(run.walkthroughs[0].contains("e2e/old.spec.ts"));
    assert!(tags(&repo, "prism-release-*").is_empty());
    assert_eq!(
        run.state.acceptance.as_ref().unwrap().outcome.as_deref(),
        Some("open_issues")
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn an_ungated_env_override_in_the_release_sources_is_a_minor_issue_with_file_and_line() {
    let repo = workspace("acc-hooks", "max_rounds = 1", "max_replans_per_subject = 3");
    std::fs::create_dir_all(repo.join("src-tauri/src")).unwrap();
    std::fs::write(
        repo.join("src-tauri/src/main.rs"),
        "fn open() {\n    let _ = std::env::var(\"APP_OPEN_PATH\");\n}\n#[cfg(debug_assertions)]\nfn hook() { let _ = std::env::var(\"APP_GATED\"); }\n",
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "app"]);
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    assert_eq!(run.state.status, RunStatus::Completed);
    let issues: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".prism/acceptance/round-1/issues.json")).unwrap(),
    )
    .unwrap();
    let hooks = issues["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "D-RELEASE-HOOKS")
        .expect("the release-hook issue");
    assert_eq!(hooks["severity"], "minor");
    let actual = hooks["actual"].as_str().unwrap();
    assert!(
        actual.contains("src-tauri/src/main.rs:2 (APP_OPEN_PATH)"),
        "{actual}"
    );
    assert!(!actual.contains("APP_GATED"), "{actual}");
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn zero_end_to_end_specs_in_an_application_is_a_major_issue_not_a_clean_result() {
    let repo = workspace(
        "acc-no-e2e",
        "max_rounds = 1",
        "max_replans_per_subject = 3\ne2e_test_globs = [\"tests/e2e/**/*.e2e.ts\"]",
    );
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    let issues: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".prism/acceptance/round-1/issues.json")).unwrap(),
    )
    .unwrap();
    let none = issues["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "D-E2E-NONE")
        .expect("the no-specs issue");
    assert_eq!(none["severity"], "major");
    assert!(none["title"]
        .as_str()
        .unwrap()
        .contains("No end-to-end specs were found under tests/e2e/**/*.e2e.ts"));
    assert!(run.state.events.iter().any(
        |e| format!("{e:?}").contains("no end-to-end specs found under tests/e2e/**/*.e2e.ts")
    ));
    assert!(tags(&repo, "prism-release-*").is_empty());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_later_release_gets_the_next_version_when_the_tag_exists() {
    let repo = workspace("acc-version", "", "max_replans_per_subject = 3");
    run_git(&repo, &["tag", "prism-release-v0.1.0"]);
    let run = run_with(&repo, vec![clean_report()], &Commands::new(|_, _| false), 1);
    assert_eq!(run.state.status, RunStatus::Completed);
    assert_eq!(
        run.state
            .acceptance
            .as_ref()
            .unwrap()
            .release_tag
            .as_deref(),
        Some("prism-release-v0.1.1")
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn an_approval_sent_while_the_run_is_live_goes_through_the_inbox_and_the_run_carries_on() {
    let repo = workspace(
        "acc-live-approve",
        "mode = \"approval\"",
        "max_replans_per_subject = 3\nmax_human_wait_secs = 60",
    );
    let reports: Vec<ReportFn> = vec![
        Box::new(|_| {
            Some(report(
                50,
                &[("Export", "broken"), ("Open", "broken")],
                vec![
                    issue("A-01", "major", "Export"),
                    issue("A-02", "major", "Open"),
                ],
                &[],
            ))
        }),
        Box::new(|_| {
            Some(report(
                90,
                &[("Export", "works"), ("Open", "broken")],
                vec![issue("A-02", "major", "Open")],
                &[("A-01", "fixed"), ("A-02", "still_present")],
            ))
        }),
        Box::new(|_| {
            Some(report(
                100,
                &[("Export", "works"), ("Open", "works")],
                vec![],
                &[("A-02", "fixed")],
            ))
        }),
    ];
    let queued: Arc<Mutex<Vec<Result<bool, String>>>> = Arc::default();
    let queued_c = Arc::clone(&queued);
    let repo_c = repo.clone();
    let person = move || {
        // The run is live (it holds the lock) and waits for approval: answer it as `prism
        // acceptance approve` does, once for each time it asks.
        for ids in [["A-01"], ["A-02"]] {
            let started = std::time::Instant::now();
            loop {
                let asking = load_run_state(&repo_c)
                    .ok()
                    .flatten()
                    .and_then(|s| s.acceptance)
                    .is_some_and(|a| {
                        a.phase == AcceptancePhase::AwaitingApproval
                            && a.candidates.iter().any(|c| c == ids[0])
                    });
                if asking {
                    break;
                }
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(60),
                    "the run never asked for {ids:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let sent =
                approve_acceptance(&repo_c, &[ids[0].to_string()]).map_err(|e| e.to_string());
            queued_c.lock().unwrap().push(sent);
            // Wait until the run took it before looking for the next question.
            let started = std::time::Instant::now();
            while load_run_state(&repo_c)
                .ok()
                .flatten()
                .and_then(|s| s.acceptance)
                .is_some_and(|a| a.phase == AcceptancePhase::AwaitingApproval)
            {
                assert!(started.elapsed() < std::time::Duration::from_secs(60));
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    };
    let commands = Commands::new(|_, _| false);
    let run = run_with_during(&repo, reports, &commands, 1, Box::new(person));
    assert_eq!(
        run.state.status,
        RunStatus::Completed,
        "{:#?}",
        run.state.events
    );
    // Both answers were queued for the live run, not applied to a saved state.
    assert_eq!(
        queued.lock().unwrap().clone(),
        vec![Ok(false), Ok(false)],
        "a live run takes approvals through its inbox"
    );
    // Each question planned exactly the approved issue.
    let subjects: Vec<&str> = run.planner.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(subjects, vec!["acceptance:round-1", "acceptance:round-2"]);
    assert!(
        run.planner[0].1.contains("A-01") && !run.planner[0].1.contains("A-02 ["),
        "{}",
        run.planner[0].1
    );
    assert!(
        run.planner[1].1.contains("A-02") && !run.planner[1].1.contains("A-01 ["),
        "{}",
        run.planner[1].1
    );
    assert!(run.state.events.iter().any(|e| e.event_type == "acceptance"
        && e.message
            .contains("approved by a person for the planner: A-01")));
    assert_eq!(tags(&repo, "prism-release-*").len(), 1);
    let acc = run.state.acceptance.as_ref().unwrap();
    assert_eq!(acc.round, 3);
    assert_eq!(acc.phase, AcceptancePhase::Finished);
    assert!(acc.release_tag.is_some());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn with_the_planner_disabled_issues_end_as_accepted_with_open_issues_no_tag_and_a_card() {
    let repo = workspace("acc-no-planner", "", "max_replans_per_subject = 0");
    let broken: ReportFn = Box::new(|_| {
        Some(report(
            40,
            &[("Export", "broken"), ("Open", "works")],
            vec![
                issue("A-01", "major", "Export"),
                issue("A-02", "minor", "Open"),
            ],
            &[],
        ))
    });
    let run = run_with(&repo, vec![broken], &Commands::new(|_, _| false), 1);
    let state = &run.state;
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    assert_eq!(acceptance_dispatches(&run), 1, "one round, no second look");
    assert!(run.planner.is_empty(), "no planner pass: {:?}", run.planner);
    assert!(
        !dag_of(&repo)
            .tickets
            .iter()
            .any(|t| t.id.starts_with("FIX")),
        "no fix tickets"
    );
    assert!(tags(&repo, "prism-release-*").is_empty());
    let acc = state.acceptance.as_ref().unwrap();
    assert_eq!(acc.outcome.as_deref(), Some("open_issues"));
    assert_eq!(acc.phase, AcceptancePhase::Finished);
    assert!(acc.release_tag.is_none());
    let board = read_board(&repo).unwrap();
    let cards: Vec<_> = board
        .iter()
        .filter(|e| e.meta_str("outcome") == Some("acceptance_round"))
        .collect();
    assert_eq!(cards.len(), 1, "one card: {cards:#?}");
    let card = cards[0];
    assert!(
        card.body.contains("accepted with open issues"),
        "{}",
        card.body
    );
    assert!(card.body.contains("A-01"), "{}", card.body);
    assert!(card.body.contains("no release tag"), "{}", card.body);
    let status = run_cli(["status"], &repo).unwrap();
    assert!(status.contains("open issues"), "{status}");
    let _ = std::fs::remove_dir_all(&repo);
}

type Strings = Arc<Mutex<Vec<String>>>;
type ReportBy = Box<dyn Fn(usize) -> serde_json::Value + Send + Sync>;

/// Harnesses for a run whose reviewer answers with `reports` (index = round - 1; `None` entries
/// are never used) and whose planner is `plan_for(prompt, call_number)`.
fn custom_registry(
    reports: Vec<ReportBy>,
    sessions: bool,
    plan_for: impl Fn(&str, usize) -> String + Send + Sync + 'static,
) -> (FakeRegistry, Strings, Strings) {
    let walks: Arc<Mutex<Vec<String>>> = Arc::default();
    let planner_prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (walks_c, pp_c) = (Arc::clone(&walks), Arc::clone(&planner_prompts));
    let seen: Arc<Mutex<usize>> = Arc::default();
    let mut claude = FakeHarness::always_advance("claude");
    if sessions {
        claude = claude.with_sessions();
    }
    let claude = claude.with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_EXECUTION_PHASE") != "acceptance" {
            return String::new();
        }
        walks_c.lock().unwrap().push(inv.prompt.clone());
        let n = {
            let mut n = seen.lock().unwrap();
            *n += 1;
            *n
        };
        let round: usize = env_val(inv, "PRISM_ACCEPTANCE_ROUND").parse().unwrap();
        let pick = reports.get(round - 1).unwrap_or(reports.last().unwrap());
        let value = pick(n);
        save_screens(inv, &value);
        fenced(value)
    }));
    let opencode =
        FakeHarness::always_advance("opencode").with_stdout_prefix(Box::new(move |inv| {
            if env_val(inv, "PRISM_STATE_ID") != "planner" {
                return String::new();
            }
            let mut calls = pp_c.lock().unwrap();
            calls.push(inv.prompt.clone());
            plan_for(&inv.prompt, calls.len())
        }));
    (
        FakeRegistry::default().with(claude).with(opencode),
        walks,
        planner_prompts,
    )
}

#[test]
fn an_issue_naming_an_area_that_is_not_listed_adds_the_area_instead_of_rejecting_the_report() {
    let repo = workspace("acc-unknown-area", "", "max_replans_per_subject = 3");
    let (registry, walks, _) = custom_registry(
        vec![Box::new(|_| {
            report(
                90,
                &[("Export", "works")],
                vec![issue("A-01", "minor", "Settings dialog")],
                &[],
            )
        })],
        true,
        |_, _| String::new(),
    );
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &Commands::new(|_, _| false))
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    assert_eq!(walks.lock().unwrap().len(), 1, "no second walkthrough");
    let acc = state.acceptance.as_ref().unwrap();
    assert!(acc.issues.iter().any(|i| i.id == "A-01"));
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_report_that_fails_validation_is_corrected_in_the_same_session_not_walked_through_again() {
    let repo = workspace("acc-same-session", "", "max_replans_per_subject = 3");
    let (registry, walks, _) = custom_registry(
        vec![Box::new(|n| {
            if n == 1 {
                // An area that is not `works` and no issue for it: a format problem.
                report(80, &[("Export", "broken")], vec![], &[])
            } else {
                report(100, &[("Export", "works")], vec![], &[])
            }
        })],
        true,
        |_, _| String::new(),
    );
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &Commands::new(|_, _| false))
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    let calls: Vec<_> = registry
        .get("claude")
        .dispatches()
        .into_iter()
        .filter(|c| c.phase == "acceptance")
        .collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].session, None);
    assert_eq!(
        calls[1].session.as_deref(),
        Some("session-claude"),
        "the correction resumes the walkthrough's session"
    );
    let walks = walks.lock().unwrap();
    assert!(
        walks[1].contains("Do NOT redo the walkthrough"),
        "{}",
        walks[1]
    );
    assert!(
        walks[1].contains("the area `Export` is not `works` but no issue names it"),
        "{}",
        walks[1]
    );
    assert!(
        !walks[1].contains("Walk through"),
        "the correction is not the full walkthrough prompt"
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_rejected_acceptance_plan_is_corrected_only_where_rejected_and_fix_tickets_get_their_files_and_own_lineage(
) {
    let repo = workspace("acc-retry-lineage", "", "max_replans_per_subject = 3");
    let ticket = |id: &str, issue_id: &str, layers: serde_json::Value| {
        serde_json::json!({
            "id": id, "title": format!("Fix {issue_id}"),
            "description": format!("Fix the acceptance issue {issue_id}"),
            "acceptance_criteria": ["the user can complete the flow in the running app"],
            "owned_paths": ["src/app/"], "layers_impacted": layers
        })
    };
    let (registry, _, planner_prompts) = custom_registry(
        vec![
            Box::new(|_| {
                report(
                    50,
                    &[("Export", "broken"), ("Open", "broken")],
                    vec![
                        issue("A-01", "major", "Export"),
                        issue("A-02", "major", "Open"),
                    ],
                    &[],
                )
            }),
            Box::new(|_| {
                report(
                    100,
                    &[("Export", "works"), ("Open", "works")],
                    vec![],
                    &[("A-01", "fixed"), ("A-02", "fixed")],
                )
            }),
        ],
        false,
        move |_, n| {
            // Attempt 1: FIXB lives in one layer only (rejected). Attempt 2: only FIXB changes.
            let second = if n == 1 {
                serde_json::json!(["Core"])
            } else {
                serde_json::json!(["Core", "CLI"])
            };
            format!(
                "```json\n{}\n```\n",
                serde_json::json!({"rationale": "fix them", "actions": [
                    {"action": "add_tickets", "milestone_id": "m1", "tickets": [
                        ticket("FIXA", "A-01", serde_json::json!(["Core", "CLI"])),
                        ticket("FIXB", "A-02", second)]}
                ]})
            )
        },
    );
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &Commands::new(|_, _| false))
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    let prompts = planner_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 2, "one rejection, one corrected plan");
    assert!(
        prompts[1].contains("The rejected plan was") && prompts[1].contains("\"FIXA\""),
        "the retry shows the rejected plan: {}",
        prompts[1]
    );
    assert!(
        prompts[1].contains("change only what the rejection names"),
        "{}",
        prompts[1]
    );
    let dag = dag_of(&repo);
    let fix_a = dag.tickets.iter().find(|t| t.id == "FIXA").unwrap();
    assert!(
        fix_a.owned_paths.contains(&"src/export.rs".to_string())
            && fix_a.owned_paths.contains(&"src/app/".to_string()),
        "{:?}",
        fix_a.owned_paths
    );
    // The acceptance round's fix tickets are a lineage of their own, not the milestone's.
    assert_eq!(state.lineage_root["FIXA"], "acceptance:round-1");
    assert_eq!(state.lineage_root["FIXB"], "acceptance:round-1");
    let _ = std::fs::remove_dir_all(&repo);
}

use phase4_support::tempdir;
