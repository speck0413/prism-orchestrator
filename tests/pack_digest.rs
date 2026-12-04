//! Digest wiring: a commands step names a pack's digest, its findings (not the raw log) reach the
//! agent, a digest only makes a gate stricter, waivers are the reviewer's, and a pack that is not
//! approved raises its card at the start of the run. The example pack is the sidecar.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::pack_run::{self, judge, Waiver};
use prism_core::packs::{self, TrustStore};
use prism_core::{run_orchestrator, CommandExecutionLog, CommandRunner, RunStatus, TicketStatus};
use prism_pack_sdk::{DigestReply, Finding};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};

/// The run's packs are process-wide, so these tests take turns.
static SERIAL: Mutex<()> = Mutex::new(());
static ENV: Once = Once::new();

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ENV.call_once(|| {
        let dir = temp_dir("pack-digest-user");
        std::env::set_var("PRISM_PACKS_DIR", dir);
    });
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

const STATES: &str = r#"
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "checks"
role = "check"
kind = "commands"
label = "Checks"
required_commands = ["checks"]
digest = { pack = "example", kind = "log" }
max_rounds = 2
on_exhausted = "human"

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/qa.md"

[[state_machines.implementation.states]]
id = "vision_e2e"
role = "milestone_e2e"
label = "Milestone E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"#;

/// A workspace with the example pack installed in the project, approved when `approved`.
fn workspace(name: &str, approved: bool) -> PathBuf {
    let repo = init_workspace(
        name,
        &Cfg {
            states: STATES,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let pack_dir = repo.join(".prism/packs/example");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/example-pack"),
        &pack_dir,
    );
    if approved {
        approve(&repo);
    }
    repo
}

fn approve(repo: &Path) {
    let found = packs::discover_standard(Some(repo));
    let pack = found.get("example").expect("example pack found");
    TrustStore::standard().unwrap().approve(pack).unwrap();
}

/// `checks` prints the log it was given; every other command passes quietly.
struct Checks {
    stdout: String,
    exit: i32,
}

impl CommandRunner for Checks {
    fn run_command(&self, command: &str, _dir: &Path) -> CommandExecutionLog {
        let is_checks = command == "checks";
        CommandExecutionLog {
            command: command.to_string(),
            exit_code: Some(if is_checks { self.exit } else { 0 }),
            success: !is_checks || self.exit == 0,
            stdout: if is_checks {
                self.stdout.clone()
            } else {
                String::new()
            },
            stderr: String::new(),
            timed_out_after_secs: None,
        }
    }
}

const BUG: &str =
    "RAWNOISE one\nERROR rtl/top.sv:12 lint_width port width mismatch\nRAWNOISE two\n";

fn implement_prompts() -> (Arc<Mutex<Vec<String>>>, FakeHarness) {
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&prompts);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "implement" {
                seen.lock().unwrap().push(inv.prompt.clone());
            }
            advance("ok")
        }),
    );
    (prompts, harness)
}

#[test]
fn a_digest_finding_fails_a_step_that_exited_zero_and_the_agent_reads_the_findings_not_the_log() {
    let _turn = serial();
    let repo = workspace("pd-stricter", true);
    let (prompts, harness) = implement_prompts();
    let checks = Checks {
        stdout: BUG.into(),
        exit: 0,
    };
    let done = run_orchestrator(&repo, &opts(1), &harness, &checks).unwrap();
    assert_ne!(done.tickets["A"].status, TicketStatus::Verified);
    let prompts = prompts.lock().unwrap();
    assert!(prompts.len() >= 2, "sent back to the implementer");
    let second = &prompts[1];
    assert!(second.contains("rtl/top.sv:12"), "{second}");
    assert!(second.contains("lint_width"), "{second}");
    assert!(second.contains("1 blocking finding"), "{second}");
    assert!(second.contains("exited 0"), "{second}");
    assert!(
        !second.contains("RAWNOISE"),
        "the raw log is not repeated: {second}"
    );
    assert!(
        done.pack_alerts.is_empty(),
        "an approved pack raises no card: {:?}",
        done.pack_alerts
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_non_zero_exit_always_fails_whatever_the_digest_and_the_waivers_say() {
    let _turn = serial();
    let repo = workspace("pd-exit", true);
    fs::create_dir_all(repo.join(".prism/waivers")).unwrap();
    fs::write(
        repo.join(".prism/waivers/example.toml"),
        "[[waiver]]\nrule = \"lint_width\"\nfile = \"rtl/**\"\nreason = \"reviewed\"\n",
    )
    .unwrap();
    let (_, harness) = implement_prompts();
    let checks = Checks {
        stdout: BUG.into(),
        exit: 1,
    };
    let done = run_orchestrator(&repo, &opts(1), &harness, &checks).unwrap();
    assert_ne!(done.tickets["A"].status, TicketStatus::Verified);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_reviewer_waiver_lets_a_zero_exit_finding_through() {
    let _turn = serial();
    let repo = workspace("pd-waiver", true);
    fs::create_dir_all(repo.join(".prism/waivers")).unwrap();
    fs::write(
        repo.join(".prism/waivers/example.toml"),
        "[[waiver]]\nrule = \"lint_width\"\nfile = \"rtl/**\"\nreason = \"the width is intended\"\n",
    )
    .unwrap();
    let (_, harness) = implement_prompts();
    let checks = Checks {
        stdout: BUG.into(),
        exit: 0,
    };
    let done = run_orchestrator(&repo, &opts(1), &harness, &checks).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert_eq!(done.tickets["A"].status, TicketStatus::Verified);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn an_unapproved_or_changed_pack_raises_its_card_at_the_start_of_the_run_and_the_defaults_apply() {
    let _turn = serial();
    let repo = workspace("pd-card", false);
    let (_, harness) = implement_prompts();
    // The exit code alone decides while the pack is not approved: a clean exit passes.
    let checks = Checks {
        stdout: BUG.into(),
        exit: 0,
    };
    let done = run_orchestrator(&repo, &opts(1), &harness, &checks).unwrap();
    assert_eq!(done.tickets["A"].status, TicketStatus::Verified);
    let alert = &done.pack_alerts["example"];
    assert_eq!(alert.kind, "pack_needs_approval");
    let board = fs::read_to_string(repo.join(".prism/state/board.jsonl")).unwrap_or_default();
    assert!(
        board.contains("pack_needs_approval"),
        "the card is on the board too"
    );
    let _ = fs::remove_dir_all(&repo);

    // Approved once, then edited: it asks again.
    let repo = workspace("pd-changed", true);
    fs::write(
        repo.join(".prism/packs/example/pack.sh"),
        "#!/bin/sh\nexit 0\n",
    )
    .unwrap();
    let (_, harness) = implement_prompts();
    let done = run_orchestrator(&repo, &opts(1), &harness, &checks).unwrap();
    assert_eq!(done.pack_alerts["example"].kind, "pack_changed");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_project_without_packs_is_unchanged() {
    let _turn = serial();
    let repo = init_workspace("pd-none", &Cfg::default(), "implement", &[("A", &[])], None);
    let done = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &Checks {
            stdout: String::new(),
            exit: 0,
        },
    )
    .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(done.pack_alerts.is_empty());
    let json = serde_json::to_string(&done).unwrap();
    assert!(!json.contains("pack_alerts"));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn agents_may_run_pack_tools_only_for_approved_packs() {
    let _turn = serial();
    let repo = workspace("pd-allow", false);
    let config = prism_core::PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    // The example pack is used through the digest its flow names.
    assert!(pack_run::approved_allow_prefixes(Some(&repo), &config).is_empty());
    approve(&repo);
    let allowed = pack_run::approved_allow_prefixes(Some(&repo), &config);
    assert!(
        allowed.contains(&"prism pack run example".to_string()),
        "{allowed:?}"
    );
    // Never `pack approve`.
    assert!(allowed.iter().all(|p| p.contains("pack run")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn the_app_lists_approves_and_shows_evidence() {
    use prism_core::pack_ui;
    let _turn = serial();
    let repo = workspace("pd-ui", false);
    let before = pack_ui::list_addons(Some(&repo));
    assert_eq!(before.len(), 1);
    assert_eq!(
        (before[0].id.as_str(), before[0].trust.as_str()),
        ("example", "new")
    );
    assert!(!before[0].on && !before[0].signed);
    // An alert for the new pack goes away once a person approved; a failing card stays.
    let mut alerts = std::collections::BTreeMap::new();
    for (id, kind) in [
        ("example", "pack_needs_approval"),
        ("other", "pack_failing"),
    ] {
        alerts.insert(
            id.into(),
            pack_run::PackAlert {
                pack: id.into(),
                kind: kind.into(),
                ..Default::default()
            },
        );
    }
    pack_ui::prune_approved_alerts(&mut alerts, &repo);
    assert_eq!(alerts.len(), 2);
    let after = pack_ui::approve_addon(Some(&repo), "example").unwrap();
    assert_eq!(after.trust, "approved");
    pack_ui::prune_approved_alerts(&mut alerts, &repo);
    assert_eq!(alerts.keys().collect::<Vec<_>>(), vec!["other"]);
    assert!(pack_ui::approve_addon(Some(&repo), "nope").is_err());

    // Evidence: none declared, nothing shown; declared, missing or present with the digest's line.
    assert!(pack_ui::ticket_evidence(&repo, "A").is_empty());
    let config_path = repo.join("prism.config.toml");
    let mut config = fs::read_to_string(&config_path).unwrap();
    config.push_str(
        "\n[[state_machines.implementation.evidence]]\nname = \"Coverage\"\npath = \".prism/evidence/{ticket}/coverage.txt\"\ndigest = { pack = \"example\", kind = \"evidence\" }\n",
    );
    fs::write(&config_path, config).unwrap();
    let rows = pack_ui::ticket_evidence(&repo, "A");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, "missing");
    fs::create_dir_all(repo.join(".prism/evidence/A")).unwrap();
    fs::write(
        repo.join(".prism/evidence/A/coverage.txt"),
        "coverage 96 percent\n",
    )
    .unwrap();
    let rows = pack_ui::ticket_evidence(&repo, "A");
    assert_eq!(
        (rows[0].status.as_str(), rows[0].summary.as_str()),
        ("present", "coverage 96 percent")
    );
    let _ = fs::remove_dir_all(&repo);
}

fn finding(rule: &str, severity: &str) -> Finding {
    Finding {
        file: "rtl/a.sv".into(),
        line: 3,
        rule: rule.into(),
        severity: severity.into(),
        message: "m".into(),
    }
}

fn waiver(rule: &str) -> Waiver {
    Waiver {
        rule: rule.into(),
        file: "rtl/**".into(),
        reason: "r".into(),
    }
}

#[test]
fn judge_only_ever_adds_strictness() {
    let reply = DigestReply {
        findings: vec![finding("w", "error"), finding("note", "warning")],
        summary: "s".into(),
    };
    // Exit failed: stays failed, with or without waivers.
    assert!(!judge(false, &reply, &[]).ok);
    assert!(!judge(false, &reply, &[waiver("w")]).ok);
    assert!(!judge(false, &DigestReply::default(), &[]).ok);
    // Exit passed: an error finding fails it, a warning alone does not, a waiver clears it.
    let v = judge(true, &reply, &[]);
    assert!(!v.ok);
    assert_eq!((v.blocking, v.waived), (1, 0));
    let v = judge(true, &reply, &[waiver("w")]);
    assert!(v.ok);
    assert_eq!((v.blocking, v.waived), (0, 1));
    assert!(v.text.contains("waived"));
    assert!(judge(true, &DigestReply::default(), &[]).ok);
}

#[test]
fn a_digest_text_is_at_most_forty_lines() {
    let reply = DigestReply {
        findings: (0..100)
            .map(|i| Finding {
                message: format!("problem {i}"),
                ..finding("r", "error")
            })
            .collect(),
        summary: "many\nlines".into(),
    };
    let v = judge(true, &reply, &[]);
    assert_eq!(v.text.lines().count(), pack_run::MAX_DIGEST_LINES);
    assert!(v.text.lines().last().unwrap().contains("more lines"));
    assert_eq!(v.blocking, 100);
}

#[test]
fn only_waivers_with_a_rule_and_a_reason_count_and_their_folder_is_protected() {
    let dir = temp_dir("pd-waiver-file");
    fs::create_dir_all(dir.join(".prism/waivers")).unwrap();
    fs::write(
        dir.join(".prism/waivers/p.toml"),
        "[[waiver]]\nrule = \"a\"\nreason = \"ok\"\n[[waiver]]\nrule = \"b\"\nreason = \"\"\n[[waiver]]\nrule = \"\"\nreason = \"x\"\n",
    )
    .unwrap();
    let waivers = pack_run::load_waivers(&dir, "p");
    assert_eq!(waivers.len(), 1);
    assert_eq!(waivers[0].rule, "a");
    assert!(pack_run::load_waivers(&dir, "nope").is_empty());
    assert!(pack_run::is_waiver_path(".prism/waivers/p.toml"));
    assert!(pack_run::is_waiver_path("./.prism/waivers/x/y.toml"));
    assert!(!pack_run::is_waiver_path(".prism/agents/x.md"));
}

#[test]
fn the_gate_lint_finds_inline_suppressions_in_owned_changed_files_only() {
    let dir = temp_dir("pd-gate-lint");
    fs::create_dir_all(dir.join("rtl")).unwrap();
    fs::create_dir_all(dir.join("other")).unwrap();
    fs::write(
        dir.join("rtl/a.sv"),
        "module a;\n// verilator LINT_OFF WIDTH\nendmodule\n",
    )
    .unwrap();
    fs::write(dir.join("rtl/b.sv"), "module b;\nendmodule\n").unwrap();
    fs::write(dir.join("other/c.sv"), "// lint_off\n").unwrap();
    let patterns = vec!["lint_off".to_string()];
    let owned = vec!["rtl".to_string()];
    let all = pack_run::gate_lint_findings(&dir, &owned, None, &patterns, &[]);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!((all[0].0.as_str(), all[0].1), ("rtl/a.sv", 2));
    // A file the ticket did not change is the acceptance stage's business, not the ticket's.
    let touched = vec!["rtl/b.sv".to_string()];
    assert!(pack_run::gate_lint_findings(&dir, &owned, Some(&touched), &patterns, &[]).is_empty());
    assert!(pack_run::gate_lint_findings(&dir, &owned, None, &[], &[]).is_empty());
}

#[test]
fn prism_pack_run_calls_the_packs_run_message_and_refuses_an_unapproved_pack() {
    let _turn = serial();
    let repo = workspace("pd-cli-run", false);
    let prism = |args: &[&str]| {
        let mut cmd = prism_core::process_util::command(env!("CARGO_BIN_EXE_prism"));
        cmd.args(args)
            .current_dir(&repo)
            .env("PRISM_PACKS_DIR", std::env::var("PRISM_PACKS_DIR").unwrap());
        prism_core::process_util::run_command_isolated(&mut cmd, None, None).unwrap()
    };
    let refused = prism(&["pack", "run", "example", "hierarchy", "top"]);
    assert!(!refused.success(), "{}", refused.stdout);
    assert!(
        refused.stderr.contains("not approved"),
        "{}",
        refused.stderr
    );
    approve(&repo);
    let out = prism(&["pack", "run", "example", "hierarchy", "top", "--deep"]);
    assert!(out.success(), "{} {}", out.stdout, out.stderr);
    let reply: serde_json::Value = serde_json::from_str(out.stdout.trim()).unwrap();
    assert_eq!(reply["tool"], "hierarchy");
    assert_eq!(reply["args"], serde_json::json!(["top", "--deep"]));
    let _ = fs::remove_dir_all(&repo);
}
