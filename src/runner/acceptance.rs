//! Release acceptance: the stage that runs once the final milestone has passed.
//!
//! Every milestone check can pass while the product is partly broken for its users, so the run
//! does not complete at the last milestone. It enters acceptance round N:
//!
//! 1. PRISM itself (no agent) checks a clean checkout of the integration head: setup, the build
//!    and every gate or test command with the pass and fail counts, the whole end-to-end suite
//!    (how many specs drive the real application and how many a stand-in) and the launch check of
//!    an application. Failures become issues directly.
//! 2. The acceptance reviewer (the `high_stakes_review` role) walks through EVERY capability of
//!    the specification in the real running application and returns a JSON report
//!    (`acceptance/walkthrough.md` defines the contract; [`validate`] enforces it; a malformed
//!    report is asked for once more, then a person is asked).
//! 3. PRISM writes `.prism/acceptance/round-N/report.md` and `issues.json`, posts a card, and
//!    decides: no critical or major issue completes the run and tags the release; issues at or
//!    above `[acceptance].auto_fix` go to the planner as ONE subject `acceptance:round-N` (after a
//!    person approved them in `approval` mode); when the fix tickets are verified round N+1
//!    checks everything again. `max_rounds` ends the run as accepted with open issues.
//!
//! All wording lives in `.prism/prompts/acceptance/`.

use super::*;
use crate::config::{AcceptanceMode, Severity};
use crate::real_app::E2eInventory;

/// The planner subject and board subject of a round: `acceptance:round-N`.
pub fn acceptance_subject(round: u32) -> String {
    format!("acceptance:round-{round}")
}

/// Workspace-relative folder of a round's artifacts.
pub fn round_dir_rel(round: u32) -> String {
    format!(".prism/acceptance/round-{round}")
}

/// Where the acceptance stage is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptancePhase {
    /// Nothing started yet, or the last round's fixes are verified and the next round is due.
    #[default]
    Idle,
    /// A round is being checked right now (or was when the run stopped).
    Running,
    /// `approval` mode: a person decides which issues the planner gets.
    AwaitingApproval,
    /// The issues wait for the planner.
    Planning,
    /// The planner's fix tickets are being built; the next round follows.
    Fixing,
    /// The review could not be completed (a person looks, then runs again).
    Failed,
    /// Over: the run may complete.
    Finished,
}

impl AcceptancePhase {
    pub fn as_str(self) -> &'static str {
        match self {
            AcceptancePhase::Idle => "idle",
            AcceptancePhase::Running => "running",
            AcceptancePhase::AwaitingApproval => "awaiting_approval",
            AcceptancePhase::Planning => "planning",
            AcceptancePhase::Fixing => "fixing",
            AcceptancePhase::Failed => "failed",
            AcceptancePhase::Finished => "finished",
        }
    }
}

/// One finding of a round (PRISM's own check or the reviewer's walkthrough).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceIssue {
    pub id: String,
    pub title: String,
    pub severity: Severity,
    pub area: String,
    #[serde(default)]
    pub repro_steps: Vec<String>,
    #[serde(default)]
    pub expected: String,
    #[serde(default)]
    pub actual: String,
    #[serde(default)]
    pub evidence: String,
    #[serde(default)]
    pub suspected_files: Vec<String>,
    /// `deterministic` (PRISM's own checks) or `walkthrough` (the reviewer).
    #[serde(default)]
    pub origin: String,
}

const ORIGIN_DETERMINISTIC: &str = "deterministic";
const ORIGIN_WALKTHROUGH: &str = "walkthrough";

/// A finished round, for `prism status` and the report history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundRecord {
    pub round: u32,
    #[serde(default)]
    pub percent: Option<u32>,
    pub critical: u32,
    pub major: u32,
    pub minor: u32,
    pub report: String,
}

/// The state of the acceptance stage in the run state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceState {
    /// The round in progress, or the last one finished.
    pub round: u32,
    pub phase: AcceptancePhase,
    /// Works-for-user percent of the latest walkthrough (None: not measured).
    #[serde(default)]
    pub percent: Option<u32>,
    #[serde(default)]
    pub head_sha: String,
    /// Every issue of the latest round.
    #[serde(default)]
    pub issues: Vec<AcceptanceIssue>,
    /// Ids a person may approve (at or above `auto_fix`).
    #[serde(default)]
    pub candidates: Vec<String>,
    /// Ids that go to the planner for the latest round.
    #[serde(default)]
    pub planned: Vec<String>,
    /// Fix tickets the planner created for them.
    #[serde(default)]
    pub fix_tickets: Vec<String>,
    #[serde(default)]
    pub rounds: Vec<RoundRecord>,
    /// `released` or `open_issues` once finished.
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub release_tag: Option<String>,
    /// Workspace-relative report of the latest round.
    #[serde(default)]
    pub report: Option<String>,
    /// Why the review failed.
    #[serde(default)]
    pub problem: Option<String>,
}

/// What `prism status` and the desktop banner show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceSummary {
    pub round: u32,
    pub phase: String,
    pub percent: Option<u32>,
    pub critical: u32,
    pub major: u32,
    pub minor: u32,
    pub outcome: Option<String>,
}

impl AcceptanceState {
    pub fn summary(&self) -> AcceptanceSummary {
        let count = |s: Severity| self.issues.iter().filter(|i| i.severity == s).count() as u32;
        AcceptanceSummary {
            round: self.round,
            phase: self.phase.as_str().to_string(),
            percent: self.percent,
            critical: count(Severity::Critical),
            major: count(Severity::Major),
            minor: count(Severity::Minor),
            outcome: self.outcome.clone(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The reviewer's report
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
struct AreaResult {
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    screenshot: String,
    #[serde(default)]
    check: String,
    #[serde(default)]
    notes: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct PreviousStatus {
    #[serde(default)]
    id: String,
    #[serde(default)]
    status: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Findings {
    #[serde(default)]
    works_for_user_percent: f64,
    #[serde(default)]
    areas: Vec<AreaResult>,
    #[serde(default)]
    previous: Vec<PreviousStatus>,
    #[serde(default)]
    issues: Vec<AcceptanceIssue>,
    #[serde(default)]
    unverified: Vec<String>,
}

const AREA_STATUSES: &[&str] = &["works", "partly", "broken", "unreachable"];

/// The last object of `stdout` that carries an `acceptance` key.
fn extract_findings(root: &Path, stdout: &str) -> Result<Findings, String> {
    for object in crate::planner::balanced_objects(stdout).into_iter().rev() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(object) else {
            continue;
        };
        if let Some(report) = value.get("acceptance") {
            return serde_json::from_value::<Findings>(report.clone())
                .map_err(|e| msg(root, "invalid_report_shape", &[("error", e.to_string())]));
        }
    }
    Err(msg(root, "invalid_no_report", &[]))
}

/// An issue naming an area that `areas` lacks adds that area (status `partly`, no screenshot)
/// instead of rejecting the whole report: the walkthrough is expensive and the issue is real.
fn add_missing_areas(findings: &mut Findings) {
    for issue in &findings.issues {
        let name = issue.area.trim();
        if name.is_empty() || findings.areas.iter().any(|a| a.name.trim() == name) {
            continue;
        }
        findings.areas.push(AreaResult {
            name: name.to_string(),
            status: "partly".to_string(),
            screenshot: String::new(),
            check: String::new(),
            notes: "added by PRISM: named by an issue but missing from `areas`".to_string(),
        });
    }
}

/// Check the reviewer's report against the contract. `previous_ids` are the walkthrough issues
/// of the round before; `shots_dir` is where the screenshots must be.
fn validate(
    root: &Path,
    findings: &Findings,
    previous_ids: &[String],
    shots_dir: &Path,
    evidence_dir: &Path,
) -> Result<(), String> {
    if findings.areas.is_empty() {
        return Err(msg(root, "invalid_no_areas", &[]));
    }
    let percent = findings.works_for_user_percent;
    if !(0.0..=100.0).contains(&percent) {
        return Err(msg(
            root,
            "invalid_percent",
            &[("percent", percent.to_string())],
        ));
    }
    let mut names: Vec<&str> = Vec::new();
    for area in &findings.areas {
        let name = area.name.trim();
        let status = area.status.trim();
        if name.is_empty() || names.contains(&name) || !AREA_STATUSES.contains(&status) {
            return Err(msg(
                root,
                "invalid_area",
                &[
                    ("name", name.to_string()),
                    ("status", status.to_string()),
                    ("allowed", AREA_STATUSES.join(", ")),
                ],
            ));
        }
        names.push(name);
        if status == "works" && area.screenshot.trim().is_empty() {
            return Err(msg(
                root,
                "invalid_area_evidence",
                &[
                    ("name", name.into()),
                    ("evidence_dir", evidence_dir.display().to_string()),
                ],
            ));
        }
        if !area.screenshot.trim().is_empty()
            && resolve_screenshot(root, shots_dir, area.screenshot.trim()).is_none()
        {
            return Err(msg(
                root,
                "invalid_screenshot_missing",
                &[
                    ("name", name.to_string()),
                    ("path", area.screenshot.trim().to_string()),
                    ("shots_dir", shots_dir.display().to_string()),
                    ("evidence_dir", evidence_dir.display().to_string()),
                ],
            ));
        }
    }
    let mut ids: Vec<&str> = Vec::new();
    for issue in &findings.issues {
        let id = issue.id.trim();
        if id.is_empty() || ids.contains(&id) {
            return Err(msg(root, "invalid_issue_id", &[("id", id.to_string())]));
        }
        ids.push(id);
        let missing = [
            ("title", issue.title.trim().is_empty()),
            ("expected", issue.expected.trim().is_empty()),
            ("actual", issue.actual.trim().is_empty()),
            (
                "repro_steps",
                issue.repro_steps.iter().all(|s| s.trim().is_empty()),
            ),
        ];
        if let Some((field, _)) = missing.iter().find(|(_, empty)| *empty) {
            return Err(msg(
                root,
                "invalid_issue_field",
                &[("id", id.to_string()), ("field", field.to_string())],
            ));
        }
        if !names.contains(&issue.area.trim()) {
            return Err(msg(
                root,
                "invalid_issue_area",
                &[("id", id.to_string()), ("area", issue.area.clone())],
            ));
        }
    }
    for area in &findings.areas {
        if area.status.trim() != "works"
            && !findings
                .issues
                .iter()
                .any(|i| i.area.trim() == area.name.trim())
        {
            return Err(msg(
                root,
                "invalid_area_without_issue",
                &[("name", area.name.trim().to_string())],
            ));
        }
    }
    let all_work = findings.areas.iter().all(|a| a.status.trim() == "works");
    if percent >= 100.0 && !(all_work && findings.issues.is_empty()) {
        return Err(msg(root, "invalid_percent_inconsistent", &[]));
    }
    if !previous_ids.is_empty() {
        let missing: Vec<&String> = previous_ids
            .iter()
            .filter(|id| !findings.previous.iter().any(|p| p.id.trim() == id.as_str()))
            .collect();
        if !missing.is_empty() {
            return Err(msg(
                root,
                "invalid_previous_missing",
                &[(
                    "ids",
                    missing
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                )],
            ));
        }
        for entry in &findings.previous {
            let id = entry.id.trim();
            let present = ids.contains(&id);
            match entry.status.trim() {
                "still_present" if !present => {
                    return Err(msg(root, "invalid_previous_still", &[("id", id.into())]));
                }
                "fixed" if present => {
                    return Err(msg(root, "invalid_previous_fixed", &[("id", id.into())]));
                }
                "still_present" | "fixed" => {}
                other => {
                    return Err(msg(
                        root,
                        "invalid_previous_status",
                        &[("id", id.to_string()), ("status", other.to_string())],
                    ));
                }
            }
        }
    }
    Ok(())
}

/// A screenshot the reviewer named: relative to the round's shots folder, to the workspace, or
/// absolute. `None` when no such file exists.
fn resolve_screenshot(root: &Path, shots_dir: &Path, named: &str) -> Option<PathBuf> {
    let path = Path::new(named);
    let candidates = if path.is_absolute() {
        vec![path.to_path_buf()]
    } else {
        // A name given from the checkout (`prism-evidence/round-N/x.png`) is the same file as
        // `x.png` in the copied folder.
        let mut parts = path.components();
        let from_checkout = match (parts.next(), parts.next()) {
            (Some(a), Some(_)) if a.as_os_str() == EVIDENCE_DIR_NAME => {
                Some(parts.as_path().to_path_buf())
            }
            _ => None,
        };
        let mut list = vec![shots_dir.join(path), root.join(path)];
        if let Some(rest) = from_checkout {
            list.insert(1, shots_dir.join(rest));
        }
        list
    };
    candidates.into_iter().find(|p| p.is_file())
}

/// Folder inside the reviewer's working directory where it saves its evidence.
pub(crate) const EVIDENCE_DIR_NAME: &str = "prism-evidence";

/// The evidence folder of a round inside the checkout the reviewer works in.
pub(crate) fn evidence_dir_in(checkout: &Path, round: u32) -> PathBuf {
    checkout
        .join(EVIDENCE_DIR_NAME)
        .join(format!("round-{round}"))
}

/// Copy everything the reviewer saved in its working folder into the round's evidence folder
/// in the workspace (an agent may only write inside its own working directory).
pub(crate) fn collect_evidence(evidence_dir: &Path, shots_dir: &Path) {
    fn walk(from: &Path, to: &Path, depth: usize) {
        let Ok(entries) = std::fs::read_dir(from) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let target = to.join(entry.file_name());
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < 4 {
                let _ = std::fs::create_dir_all(&target);
                walk(&path, &target, depth + 1);
            } else if kind.is_file() {
                let _ = std::fs::copy(&path, &target);
            }
        }
    }
    let _ = std::fs::create_dir_all(shots_dir);
    walk(evidence_dir, shots_dir, 0);
}

/// The wording of the acceptance stage: `acceptance/messages.md`, by key.
fn msg(root: &Path, key: &str, pairs: &[(&str, String)]) -> String {
    crate::prompts::phrase(root, "acceptance/messages", key, pairs)
}

// ---------------------------------------------------------------------------------------------
// Deterministic checks
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct CommandResult {
    command: String,
    success: bool,
    exit: String,
    passed: Option<u64>,
    failed: Option<u64>,
    output: String,
}

#[derive(Debug, Clone)]
struct SmokeResult {
    ok: bool,
    detail: String,
    command: String,
}

#[derive(Debug, Default)]
struct Deterministic {
    commands: Vec<CommandResult>,
    inventory: E2eInventory,
    /// The globs the end-to-end specs were looked for under.
    e2e_globs: Vec<String>,
    smoke: Option<SmokeResult>,
    issues: Vec<AcceptanceIssue>,
}

/// Pass and fail counts a test tool printed: cargo's `test result:` lines (summed), or a summary
/// line such as `5 passed`, `1 failed`, `Tests: 1 failed, 3 passed, 4 total`.
fn parse_counts(output: &str) -> (Option<u64>, Option<u64>) {
    let (mut passed, mut failed): (Option<u64>, Option<u64>) = (None, None);
    let add = |slot: &mut Option<u64>, n: u64| *slot = Some(slot.unwrap_or(0) + n);
    for line in output.lines() {
        let trimmed = line.trim().trim_matches('=').trim();
        let lower = trimmed.to_ascii_lowercase();
        let summary = lower.starts_with("test result:")
            || lower.starts_with("tests:")
            || lower.starts_with("tests ")
            || trimmed.chars().next().is_some_and(|c| c.is_ascii_digit());
        if !summary {
            continue;
        }
        let words: Vec<&str> = trimmed
            .split(|c: char| c.is_whitespace() || matches!(c, ';' | ',' | '(' | ')'))
            .filter(|w| !w.is_empty())
            .collect();
        for pair in words.windows(2) {
            let Ok(n) = pair[0].parse::<u64>() else {
                continue;
            };
            match pair[1] {
                "passed" => add(&mut passed, n),
                "failed" => add(&mut failed, n),
                _ => {}
            }
        }
    }
    (passed, failed)
}

/// Lower-case slug for an issue id.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 24 {
            break;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Every command acceptance runs: the merge gate commands and the required commands of every
/// state of the implementation flow (the build and the test suites), once each.
fn acceptance_commands(config: &PrismConfig) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |entry: &str| {
        let plain = crate::cmdspec::command_of(entry).trim().to_string();
        if !plain.is_empty()
            && !out
                .iter()
                .any(|c| crate::cmdspec::command_of(c).trim() == plain)
        {
            out.push(entry.to_string());
        }
    };
    for entry in merge_gate_commands(config) {
        push(&entry);
    }
    for state in config
        .state_machines
        .implementation_machines()
        .flat_map(|m| m.states.iter())
    {
        for entry in &state.required_commands {
            push(entry);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn run_deterministic<C: CommandRunner + Sync>(
    workspace_root: &Path,
    config: &PrismConfig,
    state_lock: &Mutex<(RunState, TicketDag)>,
    command_runner: &C,
    round: u32,
    head_sha: &str,
    checkout: &Path,
) -> Result<Deterministic, RunnerError> {
    let subject = acceptance_subject(round);
    let (conventions, setup_commands) = {
        let guard = lock_state(state_lock);
        (guard.1.conventions.clone(), guard.1.setup_commands.clone())
    };
    let mut out = Deterministic::default();
    let tracker = CommandTracker {
        workspace_root,
        state_lock,
        subject: subject.clone(),
        label: "acceptance check",
    };
    let issue_for_command = |out: &mut Deterministic, result: &CommandResult| {
        out.issues.push(AcceptanceIssue {
            id: format!("D-CMD-{}", slug(&result.command)),
            title: msg(
                workspace_root,
                "issue_command_title",
                &[("command", result.command.clone())],
            ),
            severity: Severity::Critical,
            area: msg(workspace_root, "area_build", &[]),
            repro_steps: vec![msg(
                workspace_root,
                "issue_command_repro",
                &[
                    ("head", head_sha.chars().take(12).collect()),
                    ("command", result.command.clone()),
                ],
            )],
            expected: msg(
                workspace_root,
                "issue_command_expected",
                &[("command", result.command.clone())],
            ),
            actual: msg(
                workspace_root,
                "issue_command_actual",
                &[
                    ("exit_code", result.exit.clone()),
                    ("output", tail_output(&result.output, 1500)),
                ],
            ),
            evidence: String::new(),
            suspected_files: Vec::new(),
            origin: ORIGIN_DETERMINISTIC.to_string(),
        });
    };
    // Setup, then every command; a failed setup is a failed check like any other.
    let mut commands: Vec<String> = Vec::new();
    for entry in &setup_commands {
        let plain = crate::cmdspec::command_of(entry).trim();
        if !plain.is_empty() {
            commands.push(entry.clone());
        }
    }
    let setup_count = commands.len();
    commands.extend(acceptance_commands(config));
    for (index, entry) in commands.iter().enumerate() {
        let in_setup = index < setup_count;
        let log = tracker.run(command_runner, entry, checkout);
        if shutdown_requested() {
            return Ok(out);
        }
        let combined = format!("{}\n{}", log.stdout, log.stderr);
        let (passed, failed) = parse_counts(&combined);
        let result = CommandResult {
            command: crate::cmdspec::command_of(entry).trim().to_string(),
            success: log.success,
            exit: log_exit_text(workspace_root, &log),
            passed,
            failed,
            output: combined,
        };
        post_gate(
            workspace_root,
            &subject,
            "acceptance",
            "acceptance check",
            &log,
            log.success,
            if log.success { "passed" } else { "failed" },
        );
        let failed_setup = in_setup && !result.success;
        if !result.success {
            issue_for_command(&mut out, &result);
        }
        out.commands.push(result);
        // Nothing after a failed setup command can be trusted.
        if failed_setup {
            break;
        }
    }
    // The whole end-to-end suite, not only the newest files.
    let (globs, patterns) = e2e_lint_settings(config, &conventions);
    out.inventory = crate::real_app::inventory_e2e_files(checkout, &globs, &patterns);
    out.e2e_globs = if globs
        .iter()
        .any(|g| !g.trim().is_empty() && !g.starts_with('!'))
    {
        globs.clone()
    } else {
        crate::real_app::DEFAULT_E2E_GLOBS
            .iter()
            .map(|g| g.to_string())
            .collect()
    };
    // An application whose plan or configuration expects end-to-end specs but has none found is
    // not a clean result.
    let expects_e2e = globs_were_configured(config, &conventions)
        || crate::real_app::test_location_names_e2e(&conventions.test_location)
        || !conventions.app_smoke.trim().is_empty()
        || config
            .runner_config()
            .app_smoke
            .is_some_and(|c| !c.trim().is_empty());
    if out.inventory.total == 0 && expects_e2e {
        out.issues.push(AcceptanceIssue {
            id: "D-E2E-NONE".to_string(),
            title: msg(
                workspace_root,
                "issue_no_e2e_title",
                &[("globs", out.e2e_globs.join(", "))],
            ),
            severity: Severity::Major,
            area: msg(workspace_root, "area_harness", &[]),
            repro_steps: vec![msg(workspace_root, "issue_no_e2e_repro", &[])],
            expected: msg(workspace_root, "issue_no_e2e_expected", &[]),
            actual: msg(
                workspace_root,
                "issue_no_e2e_actual",
                &[("globs", out.e2e_globs.join(", "))],
            ),
            evidence: String::new(),
            suspected_files: Vec::new(),
            origin: ORIGIN_DETERMINISTIC.to_string(),
        });
    }
    if !out.inventory.stand_in.is_empty() {
        let files: Vec<String> = out
            .inventory
            .stand_in
            .iter()
            .map(|(file, findings)| {
                let mut patterns: Vec<String> =
                    findings.iter().map(|f| f.pattern.clone()).collect();
                patterns.dedup();
                format!(
                    "{file} (line {}: {})",
                    findings.first().map(|f| f.line).unwrap_or(0),
                    patterns.join(", ")
                )
            })
            .collect();
        out.issues.push(AcceptanceIssue {
            id: "D-E2E".to_string(),
            title: msg(
                workspace_root,
                "issue_standin_title",
                &[
                    ("stand_in", out.inventory.stand_in.len().to_string()),
                    ("total", out.inventory.total.to_string()),
                ],
            ),
            severity: Severity::Major,
            area: msg(workspace_root, "area_harness", &[]),
            repro_steps: vec![msg(workspace_root, "issue_standin_repro", &[])],
            expected: msg(workspace_root, "issue_standin_expected", &[]),
            actual: msg(
                workspace_root,
                "issue_standin_actual",
                &[("files", files.join("; "))],
            ),
            evidence: String::new(),
            suspected_files: out
                .inventory
                .stand_in
                .iter()
                .map(|(file, _)| file.clone())
                .collect(),
            origin: ORIGIN_DETERMINISTIC.to_string(),
        });
    }
    // Test-only overrides that ship in the release build (a minor issue: it needs a look).
    let hooks = crate::real_app::scan_release_env_reads(checkout);
    if !hooks.is_empty() {
        let places: Vec<String> = hooks
            .iter()
            .take(20)
            .map(|h| format!("{}:{} ({})", h.file, h.line, h.var))
            .collect();
        let mut files: Vec<String> = hooks.iter().map(|h| h.file.clone()).collect();
        files.dedup();
        out.issues.push(AcceptanceIssue {
            id: "D-RELEASE-HOOKS".to_string(),
            title: msg(
                workspace_root,
                "issue_release_hooks_title",
                &[("count", hooks.len().to_string())],
            ),
            severity: Severity::Minor,
            area: msg(workspace_root, "area_build", &[]),
            repro_steps: vec![msg(workspace_root, "issue_release_hooks_repro", &[])],
            expected: msg(workspace_root, "issue_release_hooks_expected", &[]),
            actual: msg(
                workspace_root,
                "issue_release_hooks_actual",
                &[("places", places.join("; "))],
            ),
            evidence: String::new(),
            suspected_files: files,
            origin: ORIGIN_DETERMINISTIC.to_string(),
        });
    }
    // The launch check of an application.
    let smoke = config
        .runner_config()
        .app_smoke
        .filter(|c| !c.trim().is_empty())
        .or_else(|| Some(conventions.app_smoke.clone()).filter(|c| !c.trim().is_empty()))
        .filter(|_| config.state_machines.has_app_gates(None));
    if let Some(command) = smoke {
        let (e_state, e_model) = ("acceptance", "");
        let milestone_key = format!("acceptance-round-{round}");
        let outcome = run_app_smoke(
            workspace_root,
            state_lock,
            command_runner,
            &milestone_key,
            checkout,
            &command,
            head_sha,
            (e_state, e_model),
        )?;
        match outcome {
            Ok(rel) => {
                out.smoke = Some(SmokeResult {
                    ok: true,
                    detail: rel,
                    command: command.clone(),
                })
            }
            Err(problem) => {
                out.smoke = Some(SmokeResult {
                    ok: false,
                    detail: problem.clone(),
                    command: command.clone(),
                });
                out.issues.push(AcceptanceIssue {
                    id: "D-SMOKE".to_string(),
                    title: msg(workspace_root, "issue_smoke_title", &[]),
                    severity: Severity::Critical,
                    area: msg(workspace_root, "area_launch", &[]),
                    repro_steps: vec![msg(
                        workspace_root,
                        "issue_smoke_repro",
                        &[
                            ("head", head_sha.chars().take(12).collect()),
                            ("command", command.clone()),
                        ],
                    )],
                    expected: msg(workspace_root, "issue_smoke_expected", &[]),
                    actual: msg(
                        workspace_root,
                        "issue_smoke_actual",
                        &[("problem", problem)],
                    ),
                    evidence: String::new(),
                    suspected_files: Vec::new(),
                    origin: ORIGIN_DETERMINISTIC.to_string(),
                });
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Release tag
// ---------------------------------------------------------------------------------------------

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let core = text.trim().trim_start_matches('v');
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.split(['-', '+']).next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// The tag a clean acceptance creates: `<prefix><plan version>` (the version of the last
/// milestone), or the next patch version after the highest existing release tag when that tag is
/// taken already.
fn release_tag_name(
    workspace_root: &Path,
    config: &PrismConfig,
    dag: &TicketDag,
    round: u32,
) -> String {
    let prefix = config.acceptance_config().release_tag_prefix;
    let plan_version = dag
        .milestones
        .iter()
        .rev()
        .find(|m| !m.required_tickets.is_empty())
        .map(|m| m.version.trim().to_string())
        .filter(|v| !v.is_empty());
    let existing: Vec<String> =
        run_git_in(workspace_root, &["tag", "--list", &format!("{prefix}*")])
            .map(|out| {
                out.lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default();
    let stable_prefix = &config.git.stable_tag_prefix;
    let base = plan_version.or_else(|| {
        dag.milestones
            .iter()
            .rev()
            .find_map(|m| m.stable_git_tag.clone())
            .map(|t| t.trim_start_matches(stable_prefix.as_str()).to_string())
    });
    let Some(base) = base else {
        return format!("{prefix}v0.1.0");
    };
    let candidate = format!("{prefix}{base}");
    if !existing.contains(&candidate) {
        return candidate;
    }
    let highest = existing
        .iter()
        .filter_map(|t| parse_version(t.trim_start_matches(prefix.as_str())))
        .max();
    match highest {
        Some((major, minor, patch)) => format!("{prefix}v{major}.{minor}.{}", patch + 1),
        None => format!("{candidate}-r{round}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Scheduling
// ---------------------------------------------------------------------------------------------

/// The configured model pin applied to the agent that walks through the product: the
/// `high_stakes_review` role (with its fallback), else the milestone check's agent.
pub(super) fn acceptance_agent(config: &PrismConfig) -> ResolvedAgent {
    let acceptance = config.acceptance_config();
    let mut agent = milestone_agent(config);
    if let Some(pin) = acceptance
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        agent.pair.model = resolve_role_model(config, pin);
    }
    agent
}

/// Whether the run is at the point where acceptance has work: enabled, everything built and
/// every milestone passed, nothing blocked, and the stage is not over or waiting for a person or
/// the planner.
pub(super) fn is_due(config: &PrismConfig, rs: &RunState, dag: &TicketDag) -> bool {
    if !config.acceptance_config().enabled {
        return false;
    }
    if dag.tickets.is_empty() || !(dag.all_tickets_done() && dag.all_milestones_passed()) {
        return false;
    }
    if !rs.needs_human.is_empty()
        || !rs.base_broken.is_empty()
        || !rs.pending_milestone_replans.is_empty()
        || rs.reviews.values().any(|r| !r.handled)
        || dag.tickets.iter().any(|t| {
            matches!(
                t.status,
                TicketStatus::Blocked | TicketStatus::AwaitingHuman
            )
        })
    {
        return false;
    }
    match rs.acceptance.as_ref().map(|a| a.phase) {
        None | Some(AcceptancePhase::Idle | AcceptancePhase::Running | AcceptancePhase::Fixing) => {
            true
        }
        Some(
            AcceptancePhase::AwaitingApproval
            | AcceptancePhase::Planning
            | AcceptancePhase::Failed
            | AcceptancePhase::Finished,
        ) => false,
    }
}

/// True when release acceptance has nothing to walk through: the plan has milestones, every one
/// of them belongs to a scope, and the project has no application to launch (no app-smoke command
/// in the configuration or the plan's conventions). The scopes' own milestone checks decided
/// each milestone instead.
pub(super) fn replaced_by_scope_checks(config: &PrismConfig, dag: &TicketDag) -> bool {
    !dag.milestones.is_empty()
        && dag.milestones.iter().all(|m| m.scope.is_some())
        && dag.conventions.app_smoke.trim().is_empty()
        && config
            .runner_config()
            .app_smoke
            .is_none_or(|c| c.trim().is_empty())
}

/// End the stage without a walkthrough when [`replaced_by_scope_checks`] and the build is done,
/// saying so plainly: what stood in for the walkthrough and that no application was run. Returns
/// whether the stage was ended now.
pub(super) fn finish_with_scope_checks(
    workspace_root: &Path,
    config: &PrismConfig,
    rs: &mut RunState,
    dag: &TicketDag,
) -> Result<bool, RunnerError> {
    if !config.acceptance_config().enabled
        || dag.tickets.is_empty()
        || !(dag.all_tickets_done() && dag.all_milestones_passed())
        || !replaced_by_scope_checks(config, dag)
        || rs
            .acceptance
            .as_ref()
            .is_some_and(|a| a.phase == AcceptancePhase::Finished)
    {
        return Ok(false);
    }
    let mut lines: Vec<String> = Vec::new();
    let mut ids: Vec<&str> = dag
        .milestones
        .iter()
        .filter_map(|m| m.scope.as_deref())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        let checks = crate::scope::load(workspace_root, id)
            .map(|s| s.checks.milestone)
            .unwrap_or_default();
        lines.push(if checks.is_empty() {
            format!("scope `{id}` has no milestone checks")
        } else {
            format!("scope `{id}`: {}", checks.join("; "))
        });
    }
    let message = msg(
        workspace_root,
        "scope_checks_instead",
        &[("checks", lines.join(" | "))],
    );
    let state = rs.acceptance.get_or_insert_with(AcceptanceState::default);
    state.phase = AcceptancePhase::Finished;
    state.outcome = Some("scope_checks".to_string());
    post_board(
        workspace_root,
        BoardEntry::new(
            acceptance_subject(state.round.max(1)),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .meta("outcome", "acceptance_scope_checks"),
    );
    record_event(workspace_root, rs, info_event(None, "acceptance", message))?;
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs)?;
    Ok(true)
}

/// True when the stage is enabled and not over yet (the run may not complete).
pub(super) fn is_open(config: &PrismConfig, rs: &RunState) -> bool {
    config.acceptance_config().enabled
        && rs
            .acceptance
            .as_ref()
            .is_none_or(|a| a.phase != AcceptancePhase::Finished)
}

/// The planner subject of the stage, while its issues wait for the planner.
pub(super) fn planner_subject(rs: &RunState) -> Option<PlanSubject> {
    let state = rs.acceptance.as_ref()?;
    (state.phase == AcceptancePhase::Planning
        && !rs
            .needs_human
            .contains_key(&acceptance_subject(state.round)))
    .then_some(PlanSubject::Acceptance(state.round))
}

/// What waits for a person: the issues of a round in `approval` mode.
pub(super) fn waits_for_approval(rs: &RunState) -> Option<String> {
    let state = rs.acceptance.as_ref()?;
    (state.phase == AcceptancePhase::AwaitingApproval).then(|| acceptance_subject(state.round))
}

/// The review failed and a person has to look.
pub(super) fn is_failed(rs: &RunState) -> bool {
    rs.acceptance
        .as_ref()
        .is_some_and(|a| a.phase == AcceptancePhase::Failed)
}

/// A new run starts: a failed review is tried again, a round that was running when the run
/// stopped starts over.
pub(super) fn reset_after_restart(root: &Path, rs: &mut RunState) {
    let Some(failed_round) = rs
        .acceptance
        .as_ref()
        .filter(|a| a.phase == AcceptancePhase::Failed)
        .map(|a| a.round)
    else {
        return;
    };
    if let Some(state) = rs.acceptance.as_mut() {
        state.phase = AcceptancePhase::Idle;
        state.problem = None;
        state.round = failed_round.saturating_sub(1);
    }
    rs.needs_human.remove(&acceptance_subject(failed_round));
    let message = msg(root, "retry_reset", &[]);
    let _ = record_event(root, rs, info_event(None, "acceptance", message));
}

/// The planner handled the issues: their fix tickets are built, then the next round runs.
pub(super) fn mark_planned(rs: &mut RunState, fix_tickets: Vec<String>) {
    if let Some(state) = rs.acceptance.as_mut() {
        state.phase = AcceptancePhase::Fixing;
        state.fix_tickets = fix_tickets;
    }
}

/// The issues the planner is asked about: the reason text of its subject.
pub(super) fn subject_reason(root: &Path, rs: &RunState) -> (String, String) {
    let Some(state) = rs.acceptance.as_ref() else {
        return (String::new(), String::new());
    };
    let rows: Vec<crate::prompts::Row> = state
        .issues
        .iter()
        .filter(|i| state.planned.contains(&i.id))
        .map(issue_row)
        .collect();
    let reason = render_note(
        root,
        "acceptance/subject",
        &PromptData::new()
            .set("round", state.round.to_string())
            .set(
                "percent",
                state.percent.map(|p| p.to_string()).unwrap_or_default(),
            )
            .set("report", state.report.clone().unwrap_or_default())
            .rows("issues", rows),
    );
    (
        msg(root, "subject_title", &[("round", state.round.to_string())]),
        reason,
    )
}

fn issue_row(issue: &AcceptanceIssue) -> crate::prompts::Row {
    let steps = issue
        .repro_steps
        .iter()
        .enumerate()
        .map(|(n, step)| format!("{}. {}", n + 1, step.trim()))
        .collect::<Vec<_>>()
        .join(" ");
    crate::prompts::row([
        ("id", issue.id.clone()),
        ("severity", issue.severity.as_str().to_string()),
        ("title", issue.title.clone()),
        ("area", issue.area.clone()),
        ("origin", issue.origin.clone()),
        ("repro", steps),
        ("expected", issue.expected.clone()),
        ("actual", issue.actual.clone()),
        ("evidence", issue.evidence.clone()),
        ("files", issue.suspected_files.join(", ")),
    ])
}

/// Every id in the issues that the planner's tickets (added or amended) do not name.
pub fn unplanned_issue_ids(state: &AcceptanceState, ticket_texts: &[String]) -> Vec<String> {
    state
        .planned
        .iter()
        .filter(|id| !ticket_texts.iter().any(|text| text.contains(id.as_str())))
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Approval
// ---------------------------------------------------------------------------------------------

/// Apply a person's approval in memory: `ids` (or `all`: every candidate) go to the planner.
/// `Err` carries what was wrong.
pub(crate) fn apply_approval(
    root: &Path,
    rs: &mut RunState,
    ids: &[String],
) -> Result<String, String> {
    let Some(state) = rs.acceptance.as_mut() else {
        return Err(msg(root, "approval_none", &[]));
    };
    if state.phase != AcceptancePhase::AwaitingApproval {
        return Err(msg(root, "approval_none", &[]));
    }
    let wanted: Vec<String> = if ids.iter().any(|i| i.eq_ignore_ascii_case("all")) {
        state.candidates.clone()
    } else {
        ids.iter().map(|i| i.trim().to_string()).collect()
    };
    let unknown: Vec<String> = wanted
        .iter()
        .filter(|id| !state.issues.iter().any(|i| &i.id == *id))
        .cloned()
        .collect();
    if wanted.is_empty() || !unknown.is_empty() {
        return Err(msg(
            root,
            "approval_unknown",
            &[
                ("round", state.round.to_string()),
                ("ids", unknown.join(", ")),
            ],
        ));
    }
    state.planned = wanted.clone();
    state.phase = AcceptancePhase::Planning;
    let message = msg(
        root,
        "issues_approved",
        &[
            ("round", state.round.to_string()),
            ("ids", wanted.join(", ")),
        ],
    );
    post_board(
        root,
        BoardEntry::new(
            acceptance_subject(state.round),
            BoardKind::Decision,
            "human",
            message.clone(),
        )
        .meta("outcome", "acceptance_approved")
        .meta("approved_at", format_epoch_utc(now_epoch_secs()))
        .meta("approved_at_epoch_secs", now_epoch_secs())
        .meta("ids", wanted),
    );
    if rs.status == RunStatus::Blocked {
        rs.status = RunStatus::Paused;
    }
    Ok(message)
}

/// `prism acceptance approve <ids|all>`: queued for the active run, or applied to the saved
/// state when no run is active. Returns whether it was applied now.
pub fn approve_acceptance(workspace_root: &Path, ids: &[String]) -> Result<bool, RunnerError> {
    if active_run_pid(workspace_root).is_some() {
        append_inbox_request(
            workspace_root,
            &ControlRequest::AcceptanceApprove { ids: ids.to_vec() },
        )?;
        return Ok(false);
    }
    let Some(mut rs) = load_run_state(workspace_root)? else {
        return Err(RunnerError::TicketAction(msg(
            workspace_root,
            "approval_none",
            &[],
        )));
    };
    match apply_approval(workspace_root, &mut rs, ids) {
        Ok(message) => {
            record_event(
                workspace_root,
                &mut rs,
                info_event(None, "acceptance", message),
            )?;
            rs.updated_at_epoch_secs = now_epoch_secs();
            save_run_state(workspace_root, &rs)?;
            Ok(true)
        }
        Err(problem) => Err(RunnerError::TicketAction(problem)),
    }
}

// ---------------------------------------------------------------------------------------------
// The round
// ---------------------------------------------------------------------------------------------

/// What one call of [`run_step`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// The state changed (a round ran, issues went to the planner, a person is asked): look again.
    Progress,
    /// The stage cannot proceed now (the reviewer's pair is out of usage).
    Waiting,
}

/// Run one acceptance round: the checks, the walkthrough, the report and the decision.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_step<C>(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    worktree_mgr: &WorktreeManager,
    registry: &dyn HarnessRegistry,
    command_runner: &C,
    state_lock: &Mutex<(RunState, TicketDag)>,
    stop: &StopSignal<'_>,
) -> Result<Step, RunnerError>
where
    C: CommandRunner + Sync,
{
    let acceptance_cfg = config.acceptance_config();
    let agent = acceptance_agent(config);
    // Its agent: the role's own pair, or its fallback while that pair is out of usage.
    let (pair, on_fallback) = {
        let mut guard = lock_state(state_lock);
        let (ref mut rs, _) = *guard;
        match choose_for(config, rs, &agent) {
            AgentChoice::Run { pair, fallback } => (pair, fallback),
            AgentChoice::Wait { waiting_on } => {
                let wait = find_usage_wait(config, rs, &waiting_on).cloned();
                if let Some(wait) = wait.filter(|w| w.gave_up) {
                    let reason = usage_give_up_reason(
                        workspace_root,
                        &wait,
                        config.runner_config().max_usage_wait_secs,
                    );
                    let round = rs.acceptance.as_ref().map_or(1, |a| a.round + 1);
                    fail(workspace_root, rs, round, &reason)?;
                    return Ok(Step::Progress);
                }
                return Ok(Step::Waiting);
            }
        }
    };
    let agent_use = AgentUse::new(&pair, on_fallback);
    let model = pair.model.clone();

    // (a) The round and the commit under test.
    let head_sha = run_git_in(workspace_root, &["rev-parse", "HEAD"])?
        .trim()
        .to_string();
    let (round, previous) = {
        let mut guard = lock_state(state_lock);
        let (ref mut rs, _) = *guard;
        let state = rs.acceptance.get_or_insert_with(AcceptanceState::default);
        let round = if state.phase == AcceptancePhase::Running {
            state.round
        } else {
            state.round + 1
        };
        let previous = state.clone();
        state.round = round;
        state.phase = AcceptancePhase::Running;
        state.head_sha = head_sha.clone();
        state.problem = None;
        let message = msg(
            workspace_root,
            "round_started",
            &[
                ("round", round.to_string()),
                ("max_rounds", acceptance_cfg.max_rounds.to_string()),
                ("head", head_sha.chars().take(12).collect()),
            ],
        );
        record_event(workspace_root, rs, info_event(None, "acceptance", message))?;
        rs.updated_at_epoch_secs = now_epoch_secs();
        save_run_state(workspace_root, rs)?;
        (round, previous)
    };
    let previous_round_issues: Vec<AcceptanceIssue> = if previous.round + 1 == round
        || (previous.phase == AcceptancePhase::Running && previous.round == round)
    {
        previous.issues.clone()
    } else {
        Vec::new()
    };
    let previous_percent = previous.percent;
    let previous_round = round.saturating_sub(1);

    // (b) A clean checkout of exactly that commit.
    let checkout = match prepare_detached_checkout(
        workspace_root,
        worktree_mgr,
        dag_path,
        "acceptance",
        &format!("round-{round}"),
        &head_sha,
    ) {
        Ok(checkout) => checkout,
        Err(err) => {
            let reason = msg(
                workspace_root,
                "checkout_failed",
                &[("err", err.to_string())],
            );
            let mut guard = lock_state(state_lock);
            fail(workspace_root, &mut guard.0, round, &reason)?;
            return Ok(Step::Progress);
        }
    };
    let _checkout_guard = MilestoneCheckoutGuard {
        workspace_root,
        checkout: checkout.clone(),
    };
    let _scratch = ScratchGuard::new(
        workspace_root,
        config,
        format!("acceptance-round-{round}"),
        acceptance_subject(round),
        true,
    );

    // (c) What PRISM checks itself.
    let deterministic = run_deterministic(
        workspace_root,
        config,
        state_lock,
        command_runner,
        round,
        &head_sha,
        &checkout,
    )?;
    if shutdown_requested() || stop.requested() {
        return Ok(Step::Progress);
    }
    {
        let mut guard = lock_state(state_lock);
        let message = msg(
            workspace_root,
            "deterministic_done",
            &[
                ("round", round.to_string()),
                (
                    "commands_ok",
                    deterministic
                        .commands
                        .iter()
                        .filter(|c| c.success)
                        .count()
                        .to_string(),
                ),
                ("commands_total", deterministic.commands.len().to_string()),
                (
                    "stand_in",
                    deterministic.inventory.stand_in.len().to_string(),
                ),
                ("e2e_total", deterministic.inventory.total.to_string()),
                (
                    "e2e_summary",
                    if deterministic.inventory.total == 0 {
                        msg(
                            workspace_root,
                            "e2e_none_summary",
                            &[("globs", deterministic.e2e_globs.join(", "))],
                        )
                    } else {
                        msg(
                            workspace_root,
                            "e2e_found_summary",
                            &[
                                (
                                    "stand_in",
                                    deterministic.inventory.stand_in.len().to_string(),
                                ),
                                ("e2e_total", deterministic.inventory.total.to_string()),
                            ],
                        )
                    },
                ),
                ("issues", deterministic.issues.len().to_string()),
            ],
        );
        record_event(
            workspace_root,
            &mut guard.0,
            info_event(None, "acceptance", message),
        )?;
        save_run_state(workspace_root, &guard.0)?;
    }

    // (d) The walkthrough, unless something already fails that a user cannot get around.
    let round_dir = workspace_root.join(round_dir_rel(round));
    let shots_dir = round_dir.join("shots");
    let _ = std::fs::create_dir_all(&shots_dir);
    let evidence_dir = evidence_dir_in(&checkout, round);
    let _ = std::fs::create_dir_all(&evidence_dir);
    let blocked_by_check = deterministic
        .issues
        .iter()
        .any(|i| i.severity == Severity::Critical);
    let mut findings: Option<Findings> = None;
    if blocked_by_check {
        let message = msg(
            workspace_root,
            "walkthrough_skipped",
            &[("round", round.to_string())],
        );
        let mut guard = lock_state(state_lock);
        record_event(
            workspace_root,
            &mut guard.0,
            info_event(None, "acceptance", message),
        )?;
        save_run_state(workspace_root, &guard.0)?;
    } else {
        let walkthrough = Walkthrough {
            workspace_root,
            config,
            registry,
            state_lock,
            stop,
            pair: &pair,
            agent_use: &agent_use,
            checkout: &checkout,
            shots_dir: &shots_dir,
            evidence_dir: &evidence_dir,
            round,
            max_rounds: acceptance_cfg.max_rounds,
            head_sha: &head_sha,
            deterministic: &deterministic,
            previous_issues: &previous_round_issues,
            previous_percent,
            previous_round,
        };
        match walkthrough.run()? {
            WalkthroughResult::Report(report) => findings = Some(report),
            WalkthroughResult::UsageWait => {
                let mut guard = lock_state(state_lock);
                if let Some(state) = guard.0.acceptance.as_mut() {
                    // The same round starts over when the pair is back.
                    state.round = round.saturating_sub(1);
                    state.phase = AcceptancePhase::Idle;
                }
                save_run_state(workspace_root, &guard.0)?;
                return Ok(Step::Waiting);
            }
            WalkthroughResult::Stopped => return Ok(Step::Progress),
            WalkthroughResult::Failed(problem) => {
                let mut guard = lock_state(state_lock);
                fail(workspace_root, &mut guard.0, round, &problem)?;
                return Ok(Step::Progress);
            }
        }
    }

    // (e) Issues of the round, the report and the decision.
    finish_round(
        workspace_root,
        config,
        state_lock,
        &RoundInput {
            round,
            head_sha: &head_sha,
            deterministic: &deterministic,
            findings: findings.as_ref(),
            previous: &previous_round_issues,
            model: &model,
        },
    )?;
    Ok(Step::Progress)
}

/// The review could not be completed: a card for a person and a blocked run.
fn fail(root: &Path, rs: &mut RunState, round: u32, problem: &str) -> Result<(), RunnerError> {
    let state = rs.acceptance.get_or_insert_with(AcceptanceState::default);
    state.round = round;
    state.phase = AcceptancePhase::Failed;
    state.problem = Some(problem.to_string());
    let key = acceptance_subject(round);
    let reason = msg(
        root,
        "needs_human_failed",
        &[
            ("round", round.to_string()),
            ("problem", problem.to_string()),
        ],
    );
    rs.needs_human.insert(key.clone(), reason.clone());
    let card = render_note(
        root,
        "acceptance/card",
        &PromptData::new()
            .set("round", round.to_string())
            .set("problem", problem.to_string())
            .set("report", String::new())
            .set("percent", String::new())
            .set("fixed", "0")
            .set("critical", "0")
            .set("major", "0")
            .set("minor", "0")
            .set("max_rounds", String::new())
            .set("next_round", (round + 1).to_string())
            .set("release_tag", String::new())
            .set("auto_fix", String::new())
            .set("subject", acceptance_subject(round))
            .set("open_ids", String::new())
            .flag("is_clean", false)
            .flag("is_fixing", false)
            .flag("is_approval", false)
            .flag("is_open", false)
            .flag("is_failed", true),
    );
    post_board(
        root,
        BoardEntry::new(key.clone(), BoardKind::Decision, ORCHESTRATOR_ROLE, card)
            .meta("outcome", "acceptance_failed")
            .meta("round", round as u64),
    );
    record_event(root, rs, info_event(None, "escalation", reason))?;
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(root, rs)?;
    Ok(())
}

struct RoundInput<'a> {
    round: u32,
    head_sha: &'a str,
    deterministic: &'a Deterministic,
    findings: Option<&'a Findings>,
    previous: &'a [AcceptanceIssue],
    model: &'a str,
}

fn severity_rank(issue: &AcceptanceIssue) -> (Severity, String) {
    (issue.severity, issue.id.clone())
}

/// Write the report and issues, post the card and move the stage on.
fn finish_round(
    workspace_root: &Path,
    config: &PrismConfig,
    state_lock: &Mutex<(RunState, TicketDag)>,
    input: &RoundInput<'_>,
) -> Result<(), RunnerError> {
    let acceptance_cfg = config.acceptance_config();
    let round = input.round;
    let mut issues: Vec<AcceptanceIssue> = input.deterministic.issues.clone();
    if let Some(findings) = input.findings {
        for issue in &findings.issues {
            let mut issue = issue.clone();
            issue.origin = ORIGIN_WALKTHROUGH.to_string();
            issues.push(issue);
        }
    }
    issues.sort_by_key(severity_rank);
    let percent = input
        .findings
        .map(|f| f.works_for_user_percent.round().clamp(0.0, 100.0) as u32);
    let count = |s: Severity| issues.iter().filter(|i| i.severity == s).count() as u32;
    let (critical, major, minor) = (
        count(Severity::Critical),
        count(Severity::Major),
        count(Severity::Minor),
    );

    // Earlier issues: fixed or still present.
    let mut previous_rows: Vec<crate::prompts::Row> = Vec::new();
    let mut fixed_count = 0u32;
    for old in input.previous {
        let status = if old.origin == ORIGIN_DETERMINISTIC {
            issues.iter().any(|i| i.id == old.id)
        } else {
            match input.findings {
                Some(findings) => findings
                    .previous
                    .iter()
                    .find(|p| p.id.trim() == old.id)
                    .map(|p| p.status.trim() == "still_present")
                    .unwrap_or_else(|| issues.iter().any(|i| i.id == old.id)),
                None => true,
            }
        };
        let walkthrough_skipped = old.origin == ORIGIN_WALKTHROUGH && input.findings.is_none();
        if !status {
            fixed_count += 1;
        }
        previous_rows.push(crate::prompts::row([
            ("id", old.id.clone()),
            ("title", old.title.clone()),
            (
                "status",
                msg(
                    workspace_root,
                    if walkthrough_skipped {
                        "previous_not_checked"
                    } else if status {
                        "previous_still_present"
                    } else {
                        "previous_fixed"
                    },
                    &[],
                ),
            ),
        ]));
    }

    // What to do with them.
    let candidates: Vec<String> = issues
        .iter()
        .filter(|i| i.severity.at_or_above(acceptance_cfg.auto_fix))
        .map(|i| i.id.clone())
        .collect();
    let release_blocking = issues
        .iter()
        .any(|i| matches!(i.severity, Severity::Critical | Severity::Major));
    let planner_enabled = config.runner_config().max_replans_per_subject > 0;
    let clean = candidates.is_empty() && !release_blocking;
    let out_of_rounds = round >= acceptance_cfg.max_rounds || !planner_enabled;
    let (next_phase, outcome) = if clean {
        (AcceptancePhase::Finished, Some("released"))
    } else if candidates.is_empty() {
        // Nothing at or above the fix threshold, but a major issue below a `critical` threshold:
        // reported, and the stage ends open.
        (AcceptancePhase::Finished, Some("open_issues"))
    } else if out_of_rounds {
        (AcceptancePhase::Finished, Some("open_issues"))
    } else if acceptance_cfg.mode == AcceptanceMode::Approval {
        (AcceptancePhase::AwaitingApproval, None)
    } else {
        (AcceptancePhase::Planning, None)
    };

    // The release tag of a clean round.
    let mut release_tag: Option<String> = None;
    let mut tag_error: Option<String> = None;
    if outcome == Some("released") {
        let name = {
            let guard = lock_state(state_lock);
            release_tag_name(workspace_root, config, &guard.1, round)
        };
        match run_git_in(workspace_root, &["tag", "-f", &name, input.head_sha]) {
            Ok(_) => release_tag = Some(name),
            Err(err) => tag_error = Some(format!("{name}: {err}")),
        }
    }

    // The report and the issue list.
    let report_rel = format!("{}/report.md", round_dir_rel(round));
    let outcome_text = match (outcome, next_phase) {
        (Some("released"), _) => msg(
            workspace_root,
            "outcome_released",
            &[("tag", release_tag.clone().unwrap_or_default())],
        ),
        (Some(_), _) => msg(workspace_root, "outcome_open", &[]),
        (None, AcceptancePhase::AwaitingApproval) => msg(workspace_root, "outcome_approval", &[]),
        _ => msg(
            workspace_root,
            "outcome_fixing",
            &[("next", (round + 1).to_string())],
        ),
    };
    let report = render_report(
        workspace_root,
        config,
        input,
        &issues,
        percent,
        &previous_rows,
        &outcome_text,
        (critical, major, minor),
    );
    let round_dir = workspace_root.join(round_dir_rel(round));
    let _ = std::fs::create_dir_all(&round_dir);
    let _ = std::fs::write(workspace_root.join(&report_rel), &report);
    let issues_json = serde_json::json!({
        "round": round,
        "commit": input.head_sha,
        "works_for_user_percent": percent,
        "critical": critical, "major": major, "minor": minor,
        "issues": issues,
        "previous": previous_rows.iter().map(|r| serde_json::json!({
            "id": r.get("id"), "title": r.get("title"), "status": r.get("status")
        })).collect::<Vec<_>>(),
    });
    let _ = std::fs::write(
        round_dir.join("issues.json"),
        serde_json::to_string_pretty(&issues_json).unwrap_or_default(),
    );

    // State, card and events.
    let subject_key = acceptance_subject(round);
    let mut guard = lock_state(state_lock);
    let (ref mut rs, _) = *guard;
    let open_ids = candidates.join(", ");
    {
        let state = rs.acceptance.get_or_insert_with(AcceptanceState::default);
        state.round = round;
        state.percent = percent;
        state.head_sha = input.head_sha.to_string();
        state.issues = issues.clone();
        state.candidates = candidates.clone();
        state.planned = if next_phase == AcceptancePhase::Planning {
            candidates.clone()
        } else {
            Vec::new()
        };
        state.fix_tickets.clear();
        state.phase = next_phase;
        state.outcome = outcome.map(str::to_string);
        state.release_tag = release_tag.clone();
        state.report = Some(report_rel.clone());
        state.rounds.retain(|r| r.round != round);
        state.rounds.push(RoundRecord {
            round,
            percent,
            critical,
            major,
            minor,
            report: report_rel.clone(),
        });
    }
    let card = render_note(
        workspace_root,
        "acceptance/card",
        &PromptData::new()
            .set("round", round.to_string())
            .set("max_rounds", acceptance_cfg.max_rounds.to_string())
            .set("next_round", (round + 1).to_string())
            .set(
                "percent",
                percent.map(|p| p.to_string()).unwrap_or_default(),
            )
            .set("critical", critical.to_string())
            .set("major", major.to_string())
            .set("minor", minor.to_string())
            .set("fixed", fixed_count.to_string())
            .set("report", report_rel.clone())
            .set("release_tag", release_tag.clone().unwrap_or_default())
            .set("auto_fix", acceptance_cfg.auto_fix.as_str())
            .set("subject", subject_key.clone())
            .set("open_ids", open_ids.clone())
            .flag("is_clean", outcome == Some("released"))
            .flag("is_fixing", next_phase == AcceptancePhase::Planning)
            .flag(
                "is_approval",
                next_phase == AcceptancePhase::AwaitingApproval,
            )
            .flag("is_open", outcome == Some("open_issues"))
            .flag("is_failed", false)
            .set("problem", String::new())
            .rows(
                "issues",
                issues
                    .iter()
                    .filter(|i| candidates.contains(&i.id))
                    .map(|i| {
                        crate::prompts::row([
                            ("id", i.id.clone()),
                            ("severity", i.severity.as_str().to_string()),
                            ("area", i.area.clone()),
                            ("title", i.title.clone()),
                        ])
                    })
                    .collect(),
            ),
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            subject_key.clone(),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            card,
        )
        .meta("outcome", "acceptance_round")
        .meta("round", round as u64)
        .meta("percent", percent.map(|p| p as u64))
        .meta("critical", critical as u64)
        .meta("major", major as u64)
        .meta("minor", minor as u64)
        .meta("report", report_rel.clone())
        .meta("phase", next_phase.as_str()),
    );
    let percent_text = percent
        .map(|p| format!("{p}%"))
        .unwrap_or_else(|| msg(workspace_root, "percent_unknown", &[]));
    let done = msg(
        workspace_root,
        "round_done",
        &[
            ("round", round.to_string()),
            ("percent", percent_text),
            ("critical", critical.to_string()),
            ("major", major.to_string()),
            ("minor", minor.to_string()),
            ("report", report_rel.clone()),
        ],
    );
    let mut event = info_event(None, "acceptance", done);
    event.model = Some(input.model.to_string());
    record_event(workspace_root, rs, event)?;
    match next_phase {
        AcceptancePhase::Planning => {
            let message = msg(
                workspace_root,
                "issues_planned",
                &[
                    ("round", round.to_string()),
                    ("count", candidates.len().to_string()),
                    ("subject", subject_key.clone()),
                    ("ids", open_ids.clone()),
                ],
            );
            record_event(workspace_root, rs, info_event(None, "acceptance", message))?;
        }
        AcceptancePhase::AwaitingApproval => {
            let message = msg(
                workspace_root,
                "approval_waiting",
                &[("round", round.to_string())],
            );
            record_event(workspace_root, rs, info_event(None, "escalation", message))?;
        }
        _ => {}
    }
    match (outcome, &release_tag, &tag_error) {
        (Some("released"), Some(tag), _) => {
            let message = msg(
                workspace_root,
                "released",
                &[
                    ("round", round.to_string()),
                    ("tag", tag.clone()),
                    ("head", input.head_sha.chars().take(12).collect()),
                ],
            );
            record_event(workspace_root, rs, info_event(None, "acceptance", message))?;
        }
        (Some("released"), None, Some(err)) => {
            let message = msg(
                workspace_root,
                "released_tag_failed",
                &[
                    ("round", round.to_string()),
                    ("tag", String::new()),
                    ("err", err.clone()),
                ],
            );
            record_event(workspace_root, rs, info_event(None, "error", message))?;
        }
        (Some("open_issues"), _, _) => {
            let message = msg(
                workspace_root,
                "accepted_open",
                &[("round", round.to_string()), ("ids", open_ids.clone())],
            );
            record_event(workspace_root, rs, info_event(None, "acceptance", message))?;
        }
        _ => {}
    }
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn render_report(
    root: &Path,
    config: &PrismConfig,
    input: &RoundInput<'_>,
    issues: &[AcceptanceIssue],
    percent: Option<u32>,
    previous_rows: &[crate::prompts::Row],
    outcome_text: &str,
    (critical, major, minor): (u32, u32, u32),
) -> String {
    let acceptance_cfg = config.acceptance_config();
    let suites: Vec<crate::prompts::Row> = input
        .deterministic
        .commands
        .iter()
        .map(|c| {
            crate::prompts::row([
                ("command", c.command.clone()),
                (
                    "result",
                    msg(
                        root,
                        if c.success {
                            "result_passed"
                        } else {
                            "result_failed"
                        },
                        &[],
                    ),
                ),
                (
                    "passed",
                    c.passed
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "-".into()),
                ),
                (
                    "failed",
                    c.failed
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "-".into()),
                ),
            ])
        })
        .collect();
    let stand_in_rows: Vec<crate::prompts::Row> = input
        .deterministic
        .inventory
        .stand_in
        .iter()
        .map(|(file, findings)| {
            let mut patterns: Vec<String> = findings
                .iter()
                .map(|f| format!("line {}: {}", f.line, f.pattern))
                .collect();
            patterns.truncate(5);
            crate::prompts::row([("file", file.clone()), ("matches", patterns.join("; "))])
        })
        .collect();
    let smoke = input.deterministic.smoke.as_ref().map(|s| {
        msg(
            root,
            if s.ok { "smoke_passed" } else { "smoke_failed" },
            &[("command", s.command.clone()), ("detail", s.detail.clone())],
        )
    });
    let areas: Vec<crate::prompts::Row> = input
        .findings
        .map(|f| {
            f.areas
                .iter()
                .map(|a| {
                    crate::prompts::row([
                        ("name", a.name.trim().to_string()),
                        ("status", a.status.trim().to_string()),
                        (
                            "screenshot",
                            if a.screenshot.trim().is_empty() {
                                "-".to_string()
                            } else {
                                format!(
                                    "shots/{}",
                                    a.screenshot.trim().trim_start_matches("shots/")
                                )
                            },
                        ),
                        ("check", a.check.trim().to_string()),
                        ("notes", a.notes.trim().to_string()),
                    ])
                })
                .collect()
        })
        .unwrap_or_default();
    let unverified: Vec<String> = input
        .findings
        .map(|f| f.unverified.clone())
        .unwrap_or_default();
    let backlog: Vec<crate::prompts::Row> = issues
        .iter()
        .filter(|i| !i.severity.at_or_above(acceptance_cfg.auto_fix))
        .map(|i| {
            crate::prompts::row([
                ("id", i.id.clone()),
                ("title", i.title.clone()),
                ("area", i.area.clone()),
            ])
        })
        .collect();
    let data = PromptData::new()
        .set("round", input.round.to_string())
        .set("max_rounds", acceptance_cfg.max_rounds.to_string())
        .set("commit_sha", input.head_sha.to_string())
        .set("generated", format_epoch_utc(now_epoch_secs()))
        .set(
            "percent",
            percent.map(|p| p.to_string()).unwrap_or_default(),
        )
        .set("outcome", outcome_text.to_string())
        .rows("suites", suites)
        .set("e2e_total", input.deterministic.inventory.total.to_string())
        .set(
            "e2e_real",
            input.deterministic.inventory.real.len().to_string(),
        )
        .set(
            "e2e_stand_in",
            input.deterministic.inventory.stand_in.len().to_string(),
        )
        .rows("stand_in_rows", stand_in_rows)
        .opt("smoke", smoke.as_deref())
        .rows("areas", areas)
        .rows("previous", previous_rows.to_vec())
        .set("critical", critical.to_string())
        .set("major", major.to_string())
        .set("minor", minor.to_string())
        .rows("issues", issues.iter().map(issue_row).collect())
        .rows("backlog", backlog)
        .list("unverified", unverified)
        .list(
            "person_checks",
            crate::decisions::SpecRecord::load(root)
                .checks_for_person()
                .iter()
                .map(|c| c.text.clone())
                .collect::<Vec<_>>(),
        );
    render_prompt(root, "acceptance/report", &data)
}

// ---------------------------------------------------------------------------------------------
// The walkthrough dispatch
// ---------------------------------------------------------------------------------------------

enum WalkthroughResult {
    Report(Findings),
    UsageWait,
    Stopped,
    Failed(String),
}

struct Walkthrough<'a> {
    workspace_root: &'a Path,
    config: &'a PrismConfig,
    registry: &'a dyn HarnessRegistry,
    state_lock: &'a Mutex<(RunState, TicketDag)>,
    stop: &'a StopSignal<'a>,
    pair: &'a AgentPair,
    agent_use: &'a AgentUse,
    checkout: &'a Path,
    shots_dir: &'a Path,
    evidence_dir: &'a Path,
    round: u32,
    max_rounds: u32,
    head_sha: &'a str,
    deterministic: &'a Deterministic,
    previous_issues: &'a [AcceptanceIssue],
    previous_percent: Option<u32>,
    previous_round: u32,
}

enum Dispatched {
    Output(Box<HarnessOutput>),
    UsageWait,
    Stopped,
    Failed(String),
}

impl Walkthrough<'_> {
    fn prompt(&self, previous_error: Option<&str>) -> String {
        let root = self.workspace_root;
        let inventory = &self.deterministic.inventory;
        let checks: Vec<String> = self
            .deterministic
            .commands
            .iter()
            .map(|c| {
                let counts = match (c.passed, c.failed) {
                    (None, None) => String::new(),
                    (p, f) => msg(
                        root,
                        "check_counts",
                        &[
                            ("passed", p.unwrap_or(0).to_string()),
                            ("failed", f.unwrap_or(0).to_string()),
                        ],
                    ),
                };
                msg(
                    root,
                    "check_line",
                    &[
                        ("command", c.command.clone()),
                        (
                            "result",
                            msg(
                                root,
                                if c.success {
                                    "result_passed"
                                } else {
                                    "result_failed"
                                },
                                &[],
                            ),
                        ),
                        ("counts", counts),
                    ],
                )
            })
            .collect();
        let (domain_profile, project_summary, ui_guide) = {
            let guard = lock_state(self.state_lock);
            (
                guard.0.domain_profile.clone(),
                guard.1.summary_for_prompts().to_string(),
                guard.1.conventions.ui_guide.clone(),
            )
        };
        let design = crate::design::context(
            &self.config.design_config(),
            &ui_guide,
            &domain_profile,
            self.checkout,
            root,
        );
        let is_gui = domain_profile == "ui_ux_app";
        let spec_path = Some(self.config.planning.spec_path.trim())
            .filter(|p| !p.is_empty() && self.checkout.join(p).is_file());
        let app_smoke = self
            .deterministic
            .smoke
            .as_ref()
            .map(|s| s.command.clone())
            .unwrap_or_default();
        let agent_spec = crate::prompts::read_agent_spec(root, HIGH_STAKES_AGENT_FILE);
        // What the person confirmed as "how we will know it works": the reviewer exercises the
        // checks and leaves the ones the person keeps for themselves to them.
        let record = crate::decisions::SpecRecord::load(root);
        let (person_checks, plan_checks): (Vec<_>, Vec<_>) =
            record.checks.iter().partition(|c| c.user_will_verify);
        let data = PromptData::new()
            .list(
                "plan_checks",
                plan_checks
                    .iter()
                    .map(|c| c.text.clone())
                    .collect::<Vec<_>>(),
            )
            .list(
                "person_checks",
                person_checks
                    .iter()
                    .map(|c| c.text.clone())
                    .collect::<Vec<_>>(),
            )
            .set("project.summary", project_summary)
            .set("domain_profile", domain_profile.clone())
            .set("round", self.round.to_string())
            .set("max_rounds", self.max_rounds.to_string())
            .set("commit_sha", self.head_sha.to_string())
            .opt("spec_path", spec_path)
            .set("app_smoke", app_smoke)
            .set("shots_dir", self.shots_dir.display().to_string())
            .set("evidence_dir", self.evidence_dir.display().to_string())
            .set(
                "evidence_rel",
                format!("{EVIDENCE_DIR_NAME}/round-{}", self.round),
            )
            .flag("is_gui", is_gui)
            .list("checks", checks)
            .set("e2e_total", inventory.total.to_string())
            .set("e2e_real", inventory.real.len().to_string())
            .set("e2e_stand_in", inventory.stand_in.len().to_string())
            .set(
                "stand_in_files",
                inventory
                    .stand_in
                    .iter()
                    .map(|(f, _)| f.clone())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
            .flag(
                "has_previous",
                self.previous_issues
                    .iter()
                    .any(|i| i.origin == ORIGIN_WALKTHROUGH),
            )
            .set("previous_round", self.previous_round.to_string())
            .set(
                "scratch",
                crate::scratch::folder_path(root, &format!("acceptance-round-{}", self.round))
                    .display()
                    .to_string(),
            )
            .set(
                "previous_percent",
                self.previous_percent
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
            )
            .rows(
                "previous_issues",
                self.previous_issues
                    .iter()
                    .filter(|i| i.origin == ORIGIN_WALKTHROUGH)
                    .map(issue_row)
                    .collect(),
            )
            .opt("previous_error", previous_error)
            .opt("agent_spec", agent_spec.as_deref().map(str::trim))
            // Not a ticket: `shared/rules.md` leaves its worktree-only lines out.
            .set("ticket.id", "");
        let data = design.apply_reporting(root, data);
        render_prompt(root, "acceptance/walkthrough", &data)
    }

    /// Dispatch the walkthrough; a report PRISM cannot use is asked for once more.
    fn run(&self) -> Result<WalkthroughResult, RunnerError> {
        let root = self.workspace_root;
        let previous_ids: Vec<String> = self
            .previous_issues
            .iter()
            .filter(|i| i.origin == ORIGIN_WALKTHROUGH)
            .map(|i| i.id.clone())
            .collect();
        let mut previous_error: Option<String> = None;
        // The first dispatch's session, when the harness reports one: a report that fails
        // validation is a format problem, so the SAME session is asked to correct it instead of
        // walking through the application again.
        let mut session: Option<String> = None;
        for attempt in 1..=2u32 {
            let prompt = match (&previous_error, &session) {
                (Some(error), Some(_)) => render_prompt(
                    root,
                    "acceptance/correction",
                    &PromptData::new()
                        .set("round", self.round.to_string())
                        .set("evidence_dir", self.evidence_dir.display().to_string())
                        .set("error", error.clone()),
                ),
                _ => self.prompt(previous_error.as_deref()),
            };
            let resume = previous_error.as_ref().and(session.clone());
            let output = match self.dispatch(&prompt, resume)? {
                Dispatched::Output(output) => *output,
                Dispatched::UsageWait => return Ok(WalkthroughResult::UsageWait),
                Dispatched::Stopped => return Ok(WalkthroughResult::Stopped),
                Dispatched::Failed(error) => {
                    return Ok(WalkthroughResult::Failed(msg(
                        root,
                        "walkthrough_failed",
                        &[("round", self.round.to_string()), ("error", error)],
                    )))
                }
            };
            if let AgentSignal::Blocked { reason, .. } = &output.signal {
                return Ok(WalkthroughResult::Failed(msg(
                    root,
                    "walkthrough_blocked",
                    &[("reason", reason.trim().to_string())],
                )));
            }
            if session.is_none() {
                session = output.session_id.clone().filter(|s| !s.trim().is_empty());
            }
            collect_evidence(self.evidence_dir, self.shots_dir);
            let checked = extract_findings(root, &output.stdout).and_then(|mut f| {
                add_missing_areas(&mut f);
                validate(root, &f, &previous_ids, self.shots_dir, self.evidence_dir).map(|_| f)
            });
            match checked {
                Ok(findings) => return Ok(WalkthroughResult::Report(findings)),
                Err(error) => {
                    let message = msg(
                        root,
                        "walkthrough_invalid",
                        &[
                            ("round", self.round.to_string()),
                            ("attempt", attempt.to_string()),
                            ("error", error.clone()),
                        ],
                    );
                    {
                        let mut guard = lock_state(self.state_lock);
                        record_event(root, &mut guard.0, info_event(None, "error", message))?;
                        save_run_state(root, &guard.0)?;
                    }
                    if attempt == 2 {
                        return Ok(WalkthroughResult::Failed(msg(
                            root,
                            "walkthrough_unusable",
                            &[("error", error)],
                        )));
                    }
                    previous_error = Some(error);
                }
            }
        }
        Ok(WalkthroughResult::Failed(String::new()))
    }

    fn dispatch(&self, prompt: &str, resume: Option<String>) -> Result<Dispatched, RunnerError> {
        let mut resume = resume;
        let root = self.workspace_root;
        let model = self.pair.model.clone();
        let adapter = match self.registry.adapter(&self.pair.harness) {
            Ok(adapter) => adapter,
            Err(err) => {
                return Ok(Dispatched::Failed(msg(
                    root,
                    "harness_not_started",
                    &[
                        ("harness", self.pair.harness.clone()),
                        ("err", err.to_string()),
                    ],
                )))
            }
        };
        // Harnesses that create a session on demand are given its id up front, so a format
        // correction can resume it.
        let chosen = if resume.is_none()
            && adapter.session_support() == crate::harness::SessionSupport::ClientChosen
        {
            let id = new_session_id();
            resume = Some(id.clone());
            Some(id)
        } else {
            None
        };
        crate::prompts::begin_read_log();
        let subject = acceptance_subject(self.round);
        let invocation = HarnessInvocation {
            working_dir: self.checkout.to_path_buf(),
            prompt: prompt.to_string(),
            model: Some(model.clone()),
            skill_file: None,
            env: vec![
                ("PRISM_ACCEPTANCE_ROUND".into(), self.round.to_string()),
                (
                    "PRISM_ACCEPTANCE_SHOTS".into(),
                    self.evidence_dir.display().to_string(),
                ),
                (
                    "PRISM_SCRATCH".into(),
                    scratch_dir_for(root, &format!("acceptance-round-{}", self.round)),
                ),
                ("PRISM_MILESTONE_SHA".into(), self.head_sha.to_string()),
                ("PRISM_STATE_ID".into(), "acceptance".into()),
                ("PRISM_MODEL".into(), model.clone()),
                ("PRISM_HARNESS".into(), self.pair.harness.clone()),
                ("PRISM_ROLE".into(), HIGH_STAKES_ROLE.into()),
                ("PRISM_VISUAL_TIER".into(), "milestone_vision_e2e".into()),
                ("PRISM_EXECUTION_PHASE".into(), "acceptance".into()),
                ("PRISM_WORKSPACE_ROOT".into(), root.display().to_string()),
            ],
            resume_session: resume,
        };
        {
            let mut guard = lock_state(self.state_lock);
            let message = msg(
                root,
                "walkthrough_dispatch",
                &[
                    ("round", self.round.to_string()),
                    ("model", model.clone()),
                    ("head", self.head_sha.to_string()),
                    ("checkout", self.checkout.display().to_string()),
                ],
            );
            let mut event = info_event(None, "acceptance", message);
            event.model = Some(model.clone());
            record_event(root, &mut guard.0, event)?;
            save_run_state(root, &guard.0)?;
        }
        let backoff_secs = self.config.runner_config().backoff_secs;
        let mut backoff_attempts = 0usize;
        let mut limit_captured = false;
        let step = ActiveStepGuard::begin(
            root,
            self.state_lock,
            ActiveStep::agent(
                &subject,
                "acceptance",
                &format!("{} / {}", self.pair.harness, model),
                now_epoch_secs(),
            ),
        );
        let invoked = loop {
            match adapter.invoke(&invocation) {
                Ok(out) => break Ok(out),
                Err(err) => {
                    if !limit_captured && !shutdown_requested() {
                        if let Some(limit) = usage_limit_from_error(&err, now_epoch_secs()) {
                            limit_captured = true;
                            if let Some(probe) = capture_usage_limit(
                                root,
                                self.config,
                                self.registry,
                                self.pair,
                                Some(HIGH_STAKES_ROLE),
                                Some(&subject),
                                &err,
                                &limit,
                            )
                            .cross_check
                            {
                                account_probe(self.state_lock, &probe);
                            }
                        }
                    }
                    match backoff_secs.get(backoff_attempts).copied() {
                        Some(delay)
                            if !self.stop.requested()
                                && harness_error_is_provider_unavailable(&err) =>
                        {
                            backoff_attempts += 1;
                            sleep_unless_stopped(Duration::from_secs(delay), self.stop);
                        }
                        _ => break Err(err),
                    }
                }
            }
        };
        drop(step);
        let output = match invoked {
            Ok(out) => out,
            Err(err) => {
                if shutdown_requested() || self.stop.requested() {
                    return Ok(Dispatched::Stopped);
                }
                if let Some(limit) = usage_limit_from_error(&err, now_epoch_secs()) {
                    let mut guard = lock_state(self.state_lock);
                    let wait = mark_pair_exhausted(&mut guard.0, self.config, self.pair, &limit);
                    let message = msg(
                        root,
                        "usage_wait",
                        &[
                            ("pair", self.pair.label()),
                            ("reason", truncate_output(&limit.reason, 300)),
                            (
                                "until",
                                usage_wait_until(
                                    root,
                                    wait.resume_at_epoch_secs,
                                    wait.next_probe_at_epoch_secs,
                                ),
                            ),
                        ],
                    );
                    let mut event = info_event(None, "usage_wait", message);
                    event.agent = Some(self.agent_use.clone());
                    record_event(root, &mut guard.0, event)?;
                    save_run_state(root, &guard.0)?;
                    return Ok(Dispatched::UsageWait);
                }
                return Ok(Dispatched::Failed(tail_output(&err.to_string(), 1500)));
            }
        };
        // Token accounting under role `acceptance`.
        {
            let usage = dispatch_usage(&output, &invocation.prompt);
            let mut guard = lock_state(self.state_lock);
            let rs = &mut guard.0;
            accumulate_usage(rs, self.agent_use, "acceptance", &usage);
            let mut event = info_event(
                None,
                "usage",
                usage_message(&subject, "acceptance", &model, &usage),
            );
            event.state = Some("acceptance".to_string());
            event.model = Some(model.clone());
            event.tokens = Some(usage.total_tokens() as usize);
            event.estimated = usage.estimated;
            event.usage = Some(usage);
            event.agent = Some(self.agent_use.clone());
            event.config = Some(dispatch_config(
                root,
                self.config,
                rs,
                &self.pair.harness,
                &model,
            )?);
            record_event(root, rs, event)?;
            save_run_state(root, rs)?;
        }
        let mut output = output;
        if output.session_id.is_none() {
            output.session_id = chosen;
        }
        Ok(Dispatched::Output(Box::new(output)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_read_from_the_summary_lines_of_common_test_tools() {
        assert_eq!(
            parse_counts("running 3 tests\ntest result: ok. 12 passed; 0 failed; 1 ignored\ntest result: ok. 5 passed; 2 failed; 0 ignored"),
            (Some(17), Some(2))
        );
        assert_eq!(parse_counts("  7 passed (3s)"), (Some(7), None));
        assert_eq!(
            parse_counts("Tests: 1 failed, 3 passed, 4 total"),
            (Some(3), Some(1))
        );
        assert_eq!(
            parse_counts("=== 3 passed, 1 failed in 0.5s ==="),
            (Some(3), Some(1))
        );
        assert_eq!(parse_counts("build finished"), (None, None));
    }

    #[test]
    fn versions_parse_and_slugs_are_short_and_plain() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.4.10-rc1"), Some((0, 4, 10)));
        assert_eq!(parse_version("latest"), None);
        assert_eq!(slug("cargo test --workspace"), "cargo-test-workspace");
        assert!(slug(&"x".repeat(80)).len() <= 24);
    }

    #[test]
    fn severity_thresholds_are_ordered() {
        assert!(Severity::Critical.at_or_above(Severity::Major));
        assert!(Severity::Major.at_or_above(Severity::Major));
        assert!(!Severity::Minor.at_or_above(Severity::Major));
        assert!(Severity::Minor.at_or_above(Severity::Minor));
        assert!(!Severity::Major.at_or_above(Severity::Critical));
    }
}
