//! The run's spending cap: reading and writing `[runner] max_run_usd` the way a person sets it,
//! the planner's estimate and proposed cap, and budget requests.
//!
//! One rule governs the writes: **only a person changes the cap.** The functions marked "person"
//! (`set_cap`, `approve_proposal`, `approve_request`, `raise_cap`) are called only from the
//! person-facing paths (Settings save, the wizard's Approve, the pause card's Raise, and the
//! `prism budget set|approve|raise` commands run by the user). An agent or the planner can only
//! [`file_request`]: a record that waits as a card with Approve / Edit / Decline.

use crate::config::{PrismConfig, RunCap};
use crate::dag::{TicketDag, TicketKind, TicketStatus};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where the proposal and the requests are kept.
pub const BUDGET_STATE_REL: &str = ".prism/state/budget.json";
/// Editable averages used when a workspace has no history of its own.
pub const DEFAULTS_REL: &str = ".prism/budget/defaults.toml";
const DEFAULTS_BUILTIN: &str = include_str!("../.prism/budget/defaults.toml");

// ---------------------------------------------------------------------------------------------
// Parsing and writing the cap
// ---------------------------------------------------------------------------------------------

/// `50`, `12.5`, `-1` or `unlimited` as a cap value (-1 = unlimited). `0` and other negative
/// numbers are refused with a message.
pub fn parse_cap(text: &str) -> Result<f64, String> {
    let t = text.trim().trim_start_matches('$');
    if t.eq_ignore_ascii_case("unlimited") || t.eq_ignore_ascii_case("none") {
        return Ok(-1.0);
    }
    let v: f64 = t.parse().map_err(|_| {
        format!("'{text}' is not an amount: use a positive number of USD, -1 or `unlimited`")
    })?;
    RunCap::from_raw(Some(v)).map(|_| v)
}

fn cap_literal(value: f64) -> String {
    if value == -1.0 {
        "-1".to_string()
    } else if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{}", (value * 100.0).round() / 100.0)
    }
}

/// Write `key = <literal>` into the `[table]` of the config text, leaving every other line
/// (comments included) as it is. The table is added at the end when it is missing.
pub fn set_value_in_text(text: &str, table: &str, key: &str, literal: &str) -> String {
    let line = format!("{key} = {literal}");
    let header_line = format!("[{table}]");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let header = lines.iter().position(|l| l.trim() == header_line);
    match header {
        Some(h) => {
            let end = lines[h + 1..]
                .iter()
                .position(|l| l.trim_start().starts_with('['))
                .map_or(lines.len(), |i| h + 1 + i);
            let existing = (h + 1..end).find(|&i| {
                let t = lines[i].trim_start();
                t.starts_with(key) && t[key.len()..].trim_start().starts_with('=')
            });
            match existing {
                Some(i) => lines[i] = line,
                None => lines.insert(h + 1, line),
            }
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header_line);
            lines.push(line);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Write `max_run_usd = <value>` into the `[runner]` table of the config text.
pub fn set_cap_in_text(text: &str, value: f64) -> String {
    // The generated config's commented proposal gives way to the real line.
    let text: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("# max_run_usd"))
        .map(|l| format!("{l}\n"))
        .collect();
    set_value_in_text(&text, "runner", "max_run_usd", &cap_literal(value))
}

/// Put the planner's proposal in the config as a commented line (`# max_run_usd = <proposal>`)
/// with a one-line hint, unless the config already has a cap line or such a comment. The cap
/// stays unset until a person approves it.
pub fn note_proposal_in_config(workspace: &Path, proposed_usd: f64) -> Result<(), String> {
    let path = config_path(workspace);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if text.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("max_run_usd") || t.starts_with("# max_run_usd")
    }) {
        return Ok(());
    }
    let literal = format!(
        "{}  # proposed by the planner; `prism budget approve` applies it",
        cap_literal(proposed_usd)
    );
    std::fs::write(
        &path,
        set_value_in_text(&text, "runner", "# max_run_usd", &literal),
    )
    .map_err(|e| format!("{}: {e}", path.display()))
}

fn config_path(workspace: &Path) -> PathBuf {
    workspace.join("prism.config.toml")
}

/// The cap as written in the workspace config.
pub fn current_cap(workspace: &Path) -> Result<RunCap, String> {
    let cfg = PrismConfig::load_from_file(config_path(workspace)).map_err(|e| e.to_string())?;
    cfg.run_cap()
}

/// Person: write the cap (`-1` = unlimited) to the workspace config, keeping the rest of the
/// file. A one-off `--max-usd` kept in a stopped run's state is cleared so the new cap applies.
pub fn set_cap(workspace: &Path, value: f64) -> Result<(), String> {
    RunCap::from_raw(Some(value))?;
    let path = config_path(workspace);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::write(&path, set_cap_in_text(&text, value))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if crate::run_control::active_run_pid(workspace).is_none() {
        if let Ok(Some(mut rs)) = crate::runner::load_run_state(workspace) {
            if rs.max_run_usd_override.take().is_some() {
                let _ = crate::runner::save_run_state(workspace, &rs);
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Estimate
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct PerTicket {
    skeleton: f64,
    component: f64,
    integration: f64,
    vertical: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct Overheads {
    planner_per_ticket: f64,
    milestone_check: f64,
    acceptance_area_usd_opus: f64,
    acceptance_opus_to_default_ratio: f64,
    acceptance_expected_rounds: f64,
    acceptance_floor_usd: f64,
    rework_share: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct Range {
    low: f64,
    high: f64,
    headroom: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfidenceCfg {
    without_history: f64,
    with_full_history: f64,
    full_history_tickets: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct HistoryCfg {
    min_verified_tickets: usize,
}

/// The models the seed averages were measured with (Anthropic ids on the claude harness): with
/// real prices, the estimate is scaled by how the configured models' prices compare.
#[derive(Debug, Clone, Deserialize)]
struct SeedModels {
    implement: String,
    review: String,
}

impl Default for SeedModels {
    fn default() -> Self {
        Self {
            implement: "claude-haiku-5-5".to_string(),
            review: "claude-sonnet-5-5".to_string(),
        }
    }
}

/// The averages in `.prism/budget/defaults.toml`.
#[derive(Debug, Clone, Deserialize)]
pub struct Defaults {
    #[serde(default)]
    seed_models: SeedModels,
    per_ticket_usd: PerTicket,
    overhead_usd: Overheads,
    range: Range,
    confidence: ConfidenceCfg,
    history: HistoryCfg,
}

impl Defaults {
    /// The workspace's file, else (missing or unreadable) the factory copy. Nothing is written.
    pub fn load(workspace: &Path) -> Self {
        std::fs::read_to_string(workspace.join(DEFAULTS_REL))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_else(|| toml::from_str(DEFAULTS_BUILTIN).expect("built-in budget defaults"))
    }

    fn kind_cost(&self, kind: TicketKind) -> f64 {
        match kind {
            TicketKind::Skeleton => self.per_ticket_usd.skeleton,
            TicketKind::Component => self.per_ticket_usd.component,
            TicketKind::Integration => self.per_ticket_usd.integration,
            TicketKind::Vertical => self.per_ticket_usd.vertical,
        }
    }
}

/// Write the factory defaults to the workspace when the file is missing (new projects).
pub fn ensure_defaults_file(workspace: &Path) {
    let path = workspace.join(DEFAULTS_REL);
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, DEFAULTS_BUILTIN);
    }
}

/// One line of the estimate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EstimateLine {
    /// `skeleton`, `component`, `integration`, `vertical` (slices by kind), or `planner`,
    /// `milestone_check`, `acceptance`, `rework`.
    pub item: String,
    pub count: u32,
    pub each_usd: f64,
    pub usd: f64,
}

impl EstimateLine {
    /// The line in words, for a person (the CLI and the app).
    pub fn label(&self) -> String {
        match self.item.as_str() {
            "planner" => "planner interventions (per slice)".to_string(),
            "milestone_check" => "milestone end-to-end checks".to_string(),
            "acceptance" => {
                "release acceptance (capability areas, all expected rounds)".to_string()
            }
            "rework" => "rework from acceptance and replans (share of slices)".to_string(),
            kind => format!("{kind} slices"),
        }
    }

    /// True for a line that prices slices of one kind.
    pub fn is_slices(&self) -> bool {
        matches!(
            self.item.as_str(),
            "skeleton" | "component" | "integration" | "vertical"
        )
    }
}

/// The deterministic estimate computed from a plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BaselineEstimate {
    pub lines: Vec<EstimateLine>,
    pub total_usd: f64,
    pub low_usd: f64,
    pub high_usd: f64,
    /// What the baseline alone would propose as the cap (the estimate plus headroom).
    pub proposed_usd: f64,
    pub confidence: f64,
    /// `history` (the workspace's own finished tickets were used) or `defaults`.
    pub source: String,
    /// Verified tickets of the workspace's own history that were used (0 for defaults).
    pub history_tickets: u32,
    /// How real model prices shaped the estimate, when they did (`None`: the built-in averages
    /// and the Opus:Sonnet ratio alone).
    #[serde(default)]
    pub price_basis: Option<String>,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Round up to an amount a person would type: 0.5 steps under $10, whole dollars under $100,
/// then multiples of $5.
pub fn nice_amount(v: f64) -> f64 {
    if v < 10.0 {
        (v * 2.0).ceil() / 2.0
    } else if v < 100.0 {
        v.ceil()
    } else {
        (v / 5.0).ceil() * 5.0
    }
}

fn kind_of(dag: &TicketDag, id: &str) -> TicketKind {
    dag.tickets
        .iter()
        .find(|t| t.id == id)
        .map_or(TicketKind::Vertical, |t| t.kind)
}

/// The estimate for `dag`: tickets by kind times the per-ticket averages, plus the planner,
/// milestone-check, acceptance and rework overheads. The averages are the workspace's own when
/// its run history has enough verified tickets, else `defaults`. Without prices.
pub fn baseline_estimate(
    workspace: &Path,
    dag: &TicketDag,
    defaults: &Defaults,
) -> BaselineEstimate {
    baseline_estimate_with_areas(workspace, dag, defaults, None)
}

/// [`baseline_estimate`] with the number of capability areas of the plan (what release
/// acceptance walks through); `None` uses the milestones. Without prices: the Opus:Sonnet ratio
/// in the defaults converts the Opus acceptance seed.
pub fn baseline_estimate_with_areas(
    workspace: &Path,
    dag: &TicketDag,
    defaults: &Defaults,
    areas: Option<usize>,
) -> BaselineEstimate {
    let cfg = PrismConfig::load_from_file(workspace.join("prism.config.toml")).ok();
    baseline_estimate_priced(workspace, dag, defaults, areas, cfg.as_ref(), None)
}

/// True when the model that does the release acceptance is Opus-class: `[acceptance].model`,
/// else the `high_stakes_review` role's, else the `milestone_e2e` role's.
fn acceptance_is_opus(cfg: &PrismConfig) -> bool {
    let role = |name: &str| cfg.roles.get(name).and_then(|r| r.model.clone());
    cfg.acceptance_config()
        .model
        .or_else(|| role("high_stakes_review"))
        .or_else(|| role("milestone_e2e"))
        .map(|m| {
            cfg.resolve_model_alias(&m)
                .to_ascii_lowercase()
                .contains("opus")
        })
        .unwrap_or(false)
}

/// What real prices say about this estimate.
struct PriceBasis {
    /// Configured implement + QA models' price against the seed's (no history only).
    ticket_scale: Option<f64>,
    /// Acceptance reviewer's price against Opus's.
    acceptance_ratio: Option<f64>,
    note: Option<String>,
}

fn price_basis(
    cfg: &PrismConfig,
    book: &crate::pricing::PriceBook,
    defaults: &Defaults,
) -> PriceBasis {
    use crate::pricing::{acceptance_agent, role_agent};
    let blended = |harness: &str, model: &str| {
        book.lookup(harness, model)
            .map(|l| l.price.blended())
            .filter(|b| *b > 0.0)
    };
    let mut notes = Vec::new();
    let mix = |a: Option<f64>, b: Option<f64>| Some((a? + b?) / 2.0);
    let (imp, qa) = (role_agent(cfg, "implement"), role_agent(cfg, "qa"));
    let ticket_scale = mix(
        blended(&imp.harness, &imp.model),
        blended(&qa.harness, &qa.model),
    )
    .zip(mix(
        blended("claude", &defaults.seed_models.implement),
        blended("claude", &defaults.seed_models.review),
    ))
    .map(|(now, was)| (now / was).clamp(0.05, 20.0));
    if let Some(s) = ticket_scale {
        notes.push(format!(
            "slices at {s:.2}x the seed models' price ({} and {})",
            imp.model, qa.model
        ));
    }
    let acc = acceptance_agent(cfg);
    let acceptance_ratio = blended(&acc.harness, &acc.model)
        .zip(
            book.newest_opus()
                .map(|o| o.price.blended())
                .filter(|b| *b > 0.0),
        )
        .map(|(reviewer, opus)| reviewer / opus);
    if let Some(r) = acceptance_ratio {
        notes.push(format!("acceptance reviewer {} at {r:.2}x Opus", acc.model));
    }
    PriceBasis {
        ticket_scale,
        acceptance_ratio,
        note: (!notes.is_empty())
            .then(|| format!("prices from {}: {}", book.status.source, notes.join("; "))),
    }
}

/// [`baseline_estimate_with_areas`] with real prices when `prices` is given (`cfg` names the
/// roles' models): the slices' cost follows the configured implement and QA models' prices
/// (without a history of the workspace's own), and the acceptance reviewer's cost is the Opus
/// seed times its price against Opus's, in place of the hand-written ratio. Whatever cannot be
/// priced (a local or unknown model, no table) keeps the built-in averages and the ratio.
pub fn baseline_estimate_priced(
    workspace: &Path,
    dag: &TicketDag,
    defaults: &Defaults,
    areas: Option<usize>,
    cfg: Option<&PrismConfig>,
    prices: Option<&crate::pricing::PriceBook>,
) -> BaselineEstimate {
    let basis = match (cfg, prices) {
        (Some(c), Some(book)) if c.budget_enabled() => Some(price_basis(c, book, defaults)),
        _ => None,
    };
    let acceptance_opus = cfg.is_some_and(acceptance_is_opus);
    let mut per_ticket_scale = 1.0;
    let mut planner_each = defaults.overhead_usd.planner_per_ticket;
    let mut milestone_each = defaults.overhead_usd.milestone_check;
    let mut acceptance_round: Option<f64> = None;
    let mut history_tickets = 0u32;

    if let Ok(Some(rs)) = crate::runner::load_run_state(workspace) {
        let verified: Vec<&String> = rs
            .tickets
            .iter()
            .filter(|(_, t)| t.status == TicketStatus::Verified)
            .map(|(id, _)| id)
            .collect();
        let n = verified.len();
        if n >= defaults.history.min_verified_tickets.max(1) {
            let role = |name: &str| rs.usage_by_role.get(name).cloned().unwrap_or_default();
            let overhead_roles = ["planner", "milestone_e2e", "acceptance"];
            let ticket_cost: f64 = rs
                .usage_by_role
                .iter()
                .filter(|(r, _)| !overhead_roles.contains(&r.as_str()))
                .map(|(_, u)| u.cost_micro_usd as f64 / 1e6)
                .sum();
            let default_mix: f64 = verified
                .iter()
                .map(|id| defaults.kind_cost(kind_of(dag, id)))
                .sum();
            if ticket_cost > 0.0 && default_mix > 0.0 {
                per_ticket_scale = (ticket_cost / default_mix).clamp(0.2, 5.0);
                history_tickets = n as u32;
            }
            let planner = role("planner");
            if planner.cost_micro_usd > 0 {
                planner_each = planner.cost_micro_usd as f64 / 1e6 / n as f64;
            }
            let milestone = role("milestone_e2e");
            if milestone.cost_micro_usd > 0 && milestone.dispatches > 0 {
                milestone_each =
                    milestone.cost_micro_usd as f64 / 1e6 / milestone.dispatches as f64;
            }
            let acceptance = role("acceptance");
            let rounds = serde_json::to_value(&rs.acceptance)
                .ok()
                .and_then(|v| v.get("rounds").and_then(|r| r.as_array().map(Vec::len)))
                .unwrap_or(0);
            if acceptance.cost_micro_usd > 0 && rounds > 0 {
                acceptance_round = Some(acceptance.cost_micro_usd as f64 / 1e6 / rounds as f64);
            }
        }
    }

    if history_tickets == 0 {
        if let Some(scale) = basis.as_ref().and_then(|b| b.ticket_scale) {
            per_ticket_scale = scale;
        }
    }
    let mut lines = Vec::new();
    let mut tickets_usd = 0.0;
    let mut ticket_count = 0u32;
    for kind in [
        TicketKind::Skeleton,
        TicketKind::Component,
        TicketKind::Integration,
        TicketKind::Vertical,
    ] {
        let count = dag
            .tickets
            .iter()
            .filter(|t| t.kind == kind && t.status != TicketStatus::Superseded)
            .count() as u32;
        if count == 0 {
            continue;
        }
        let each = round2(defaults.kind_cost(kind) * per_ticket_scale);
        let usd = each * count as f64;
        tickets_usd += usd;
        ticket_count += count;
        lines.push(EstimateLine {
            item: kind.as_str().to_string(),
            count,
            each_usd: each,
            usd: round2(usd),
        });
    }
    let mut push = |item: &str, count: u32, each: f64| -> f64 {
        let usd = each * count as f64;
        lines.push(EstimateLine {
            item: item.to_string(),
            count,
            each_usd: round2(each),
            usd: round2(usd),
        });
        usd
    };
    let mut total = tickets_usd;
    total += push("planner", ticket_count, planner_each);
    total += push(
        "milestone_check",
        dag.milestones.len() as u32,
        milestone_each,
    );
    // Release acceptance: per area x expected rounds, or the workspace's own observed round.
    let o = &defaults.overhead_usd;
    let area_count = areas.unwrap_or(dag.milestones.len()).max(1) as u32;
    let per_area = match basis.as_ref().and_then(|b| b.acceptance_ratio) {
        Some(ratio) => o.acceptance_area_usd_opus * ratio,
        None if acceptance_opus => o.acceptance_area_usd_opus,
        None => o.acceptance_area_usd_opus / o.acceptance_opus_to_default_ratio.max(1.0),
    };
    let acceptance_total = match acceptance_round {
        Some(round) => round * o.acceptance_expected_rounds,
        None => per_area * area_count as f64 * o.acceptance_expected_rounds,
    }
    .max(o.acceptance_floor_usd);
    total += push(
        "acceptance",
        area_count,
        acceptance_total / area_count as f64,
    );
    total += push(
        "rework",
        1,
        tickets_usd * defaults.overhead_usd.rework_share,
    );

    let c = &defaults.confidence;
    let confidence = if history_tickets == 0 {
        c.without_history
    } else {
        let share = (history_tickets as f64 / c.full_history_tickets.max(1.0)).min(1.0);
        c.without_history + (c.with_full_history - c.without_history) * share
    };
    BaselineEstimate {
        lines,
        total_usd: round2(total),
        low_usd: round2(total * defaults.range.low),
        high_usd: round2(total * defaults.range.high),
        proposed_usd: nice_amount(total * defaults.range.headroom),
        confidence: round2(confidence.clamp(0.0, 1.0)),
        source: if history_tickets > 0 {
            "history"
        } else {
            "defaults"
        }
        .to_string(),
        history_tickets,
        price_basis: basis.and_then(|b| b.note),
    }
}

// ---------------------------------------------------------------------------------------------
// Proposal
// ---------------------------------------------------------------------------------------------

/// The cap the planner proposes with the range it expects and how sure it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetProposal {
    pub proposed_usd: f64,
    pub low_usd: f64,
    pub high_usd: f64,
    /// 0 to 1.
    pub confidence: f64,
    pub rationale: String,
    /// The deterministic estimate it was given.
    pub baseline_usd: f64,
    /// `planner` (the model's numbers, validated) or `baseline` (it gave none that were usable).
    pub source: String,
}

fn number(value: &serde_json::Value, key: &str) -> Option<f64> {
    let v = value.get(key)?;
    v.as_f64()
        .or_else(|| {
            v.as_str()
                .and_then(|s| s.trim().trim_start_matches('$').parse().ok())
        })
        .filter(|n| n.is_finite())
}

/// The proposal from the planner's `budget` object, validated against the baseline: positive,
/// `low <= proposed <= high`, confidence in 0..=1, and within a plausible distance of the
/// baseline. A missing or unusable object (or `None`) gives the baseline proposal, with the
/// confidence the history allowed.
pub fn resolve_proposal(
    baseline: &BaselineEstimate,
    defaults: &Defaults,
    reply: Option<&serde_json::Value>,
) -> BudgetProposal {
    let fallback =
        || BudgetProposal {
            proposed_usd: baseline.proposed_usd,
            low_usd: baseline.low_usd,
            high_usd: round2(baseline.high_usd.max(baseline.proposed_usd)),
            confidence: baseline.confidence,
            rationale: format!(
            "Estimated from the plan: {} slices, milestone checks and acceptance, priced from {}.",
            baseline.lines.iter().filter(|l| l.is_slices()).map(|l| l.count).sum::<u32>(),
            if baseline.source == "history" {
                format!("this workspace's {} finished slices", baseline.history_tickets)
            } else {
                format!(
                    "the built-in averages (no history here yet){}",
                    baseline
                        .price_basis
                        .as_ref()
                        .map(|b| format!(", {b}"))
                        .unwrap_or_default()
                )
            }
        ),
            baseline_usd: baseline.total_usd,
            source: "baseline".to_string(),
        };
    let Some(obj) = reply else {
        return fallback();
    };
    let (Some(proposed), Some(confidence)) =
        (number(obj, "proposed_usd"), number(obj, "confidence"))
    else {
        return fallback();
    };
    let low = number(obj, "low_usd").unwrap_or(proposed * defaults.range.low);
    let high = number(obj, "high_usd").unwrap_or(proposed * defaults.range.high);
    let base = baseline.total_usd.max(0.01);
    let sane = proposed > 0.0
        && low > 0.0
        && low <= proposed
        && proposed <= high
        && (0.0..=1.0).contains(&confidence)
        && proposed >= base * 0.3
        && proposed <= base * 8.0;
    if !sane {
        return fallback();
    }
    let rationale = obj
        .get("rationale")
        .and_then(|r| r.as_str())
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| fallback().rationale);
    BudgetProposal {
        proposed_usd: round2(proposed),
        low_usd: round2(low),
        high_usd: round2(high),
        confidence: round2(confidence),
        rationale,
        baseline_usd: baseline.total_usd,
        source: "planner".to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Requests and the stored state
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Pending,
    Approved,
    Declined,
}

/// An agent's (or the planner's) ask for a different cap. It changes nothing by itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetRequest {
    pub id: String,
    pub proposed_usd: f64,
    pub reason: String,
    /// Who asked: a role or `planner`.
    pub requested_by: String,
    pub created_epoch_secs: u64,
    pub status: RequestStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BudgetState {
    #[serde(default)]
    pub proposal: Option<BudgetProposal>,
    #[serde(default)]
    pub requests: Vec<BudgetRequest>,
}

pub fn load_state(workspace: &Path) -> BudgetState {
    std::fs::read_to_string(workspace.join(BUDGET_STATE_REL))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_state(workspace: &Path, state: &BudgetState) -> Result<(), String> {
    let path = workspace.join(BUDGET_STATE_REL);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// Keep the planner's proposal for the workspace (the wizard's Approve and `prism budget
/// approve` apply it). Does not set the cap; the config gets it as a commented line.
pub fn store_proposal(workspace: &Path, proposal: &BudgetProposal) -> Result<(), String> {
    let mut state = load_state(workspace);
    state.proposal = Some(proposal.clone());
    save_state(workspace, &state)?;
    // Best effort: a workspace without a config file just has no line to annotate.
    let _ = note_proposal_in_config(workspace, proposal.proposed_usd);
    Ok(())
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Said when something that needs cost tracking and limits is asked for while they are off.
pub const OFF_MESSAGE: &str =
    "cost tracking and limits are off (`[budget] enabled = false`): `prism budget on` turns them on";

/// `[budget] enabled` of the workspace's config (true when the file is missing or unreadable).
pub fn budget_enabled(workspace: &Path) -> bool {
    PrismConfig::load_from_file(config_path(workspace)).map_or(true, |c| c.budget_enabled())
}

/// Person: switch cost tracking and limits on or off (`[budget] enabled`). Off keeps what was
/// recorded; turning it on again shows the history.
pub fn set_enabled(workspace: &Path, enabled: bool) -> Result<(), String> {
    let path = config_path(workspace);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::write(
        &path,
        set_value_in_text(
            &text,
            "budget",
            "enabled",
            if enabled { "true" } else { "false" },
        ),
    )
    .map_err(|e| format!("{}: {e}", path.display()))
}

/// Agent or planner: ask for a cap of `proposed_usd` (a positive amount, or -1 for unlimited).
/// Only records the request and posts a card on the board; **never** writes `max_run_usd`.
pub fn file_request(
    workspace: &Path,
    proposed_usd: f64,
    reason: &str,
    requested_by: &str,
) -> Result<BudgetRequest, String> {
    if !budget_enabled(workspace) {
        return Err(OFF_MESSAGE.to_string());
    }
    RunCap::from_raw(Some(proposed_usd))?;
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(
            "say why the budget is needed: a budget request without a reason is refused".into(),
        );
    }
    let mut state = load_state(workspace);
    let request = BudgetRequest {
        id: format!("BR-{}", state.requests.len() + 1),
        proposed_usd,
        reason: reason.to_string(),
        requested_by: requested_by.trim().to_string(),
        created_epoch_secs: now_secs(),
        status: RequestStatus::Pending,
    };
    state.requests.push(request.clone());
    save_state(workspace, &state)?;
    let shown = if proposed_usd == -1.0 {
        "unlimited".to_string()
    } else {
        format!("${proposed_usd:.2}")
    };
    let _ = crate::board::append_board_entry(
        workspace,
        crate::board::BoardEntry::new(
            "run".to_string(),
            crate::board::BoardKind::Decision,
            request.requested_by.clone(),
            format!(
                "Budget request {}: {} asks for a spending cap of {shown}. Reason: {}. Nothing changes until a person approves it (`prism budget approve {}` or the Approve button).",
                request.id, request.requested_by, request.reason, request.id
            ),
        )
        .meta("outcome", "budget_request"),
    );
    Ok(request)
}

fn take_pending<'a>(state: &'a mut BudgetState, id: &str) -> Result<&'a mut BudgetRequest, String> {
    let request = state
        .requests
        .iter_mut()
        .find(|r| r.id.eq_ignore_ascii_case(id))
        .ok_or_else(|| format!("no budget request '{id}'"))?;
    if request.status != RequestStatus::Pending {
        return Err(format!(
            "budget request {} was already answered",
            request.id
        ));
    }
    Ok(request)
}

/// Person: approve a request, optionally with another amount (Edit). Writes the cap.
pub fn approve_request(workspace: &Path, id: &str, amount: Option<f64>) -> Result<f64, String> {
    let mut state = load_state(workspace);
    let request = take_pending(&mut state, id)?;
    let value = amount.unwrap_or(request.proposed_usd);
    set_cap(workspace, value)?;
    request.status = RequestStatus::Approved;
    save_state(workspace, &state)?;
    Ok(value)
}

/// Person: decline a request. The cap stays as it is.
pub fn decline_request(workspace: &Path, id: &str) -> Result<(), String> {
    let mut state = load_state(workspace);
    take_pending(&mut state, id)?.status = RequestStatus::Declined;
    save_state(workspace, &state)
}

/// Person: apply the stored proposal (optionally with another amount). Writes the cap.
pub fn approve_proposal(workspace: &Path, amount: Option<f64>) -> Result<f64, String> {
    let state = load_state(workspace);
    let value = match (amount, &state.proposal) {
        (Some(v), _) => v,
        (None, Some(p)) => p.proposed_usd,
        (None, None) => return Err(
            "there is no proposed cap: plan generation stores one, or use `prism budget set <usd>`"
                .into(),
        ),
    };
    set_cap(workspace, value)?;
    Ok(value)
}

/// What the run has spent so far, from its state.
pub fn spent_usd(workspace: &Path) -> f64 {
    crate::runner::load_run_state(workspace)
        .ok()
        .flatten()
        .map_or(0.0, |s| crate::runner::run_spent_micro(&s) as f64 / 1e6)
}

/// The amount "Raise cap" offers: the proposal's high end or spent x 1.25, whichever is larger,
/// rounded up; always above the current cap.
pub fn raise_target(workspace: &Path) -> f64 {
    let state = load_state(workspace);
    let spent = spent_usd(workspace);
    let high = state.proposal.as_ref().map_or(0.0, |p| p.high_usd);
    let mut target = nice_amount(high.max(spent * 1.25));
    if let Ok(RunCap::Usd(cap)) = current_cap(workspace) {
        if target <= cap {
            target = nice_amount(cap * 1.25);
        }
    }
    target
}

/// Person: raise the cap to [`raise_target`].
pub fn raise_cap(workspace: &Path) -> Result<f64, String> {
    let target = raise_target(workspace);
    set_cap(workspace, target)?;
    Ok(target)
}

/// What the person sees of the budget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetView {
    /// `[budget] enabled`: false = cost tracking and limits are off; nothing below is enforced
    /// or asked of the person (what was spent is still recorded).
    pub enabled: bool,
    /// `unset`, `unlimited` or `capped`.
    pub mode: String,
    pub cap_usd: Option<f64>,
    pub spent_usd: f64,
    /// A one-off cap kept in the run state (`prism run --max-usd`).
    pub run_override_usd: Option<f64>,
    pub paused_at_cap: bool,
    pub raise_to_usd: f64,
    pub proposal: Option<BudgetProposal>,
    pub requests: Vec<BudgetRequest>,
    /// Set when the configured value is invalid.
    pub problem: Option<String>,
}

pub fn view(workspace: &Path) -> BudgetView {
    let enabled = budget_enabled(workspace);
    let state = load_state(workspace);
    let (mode, cap, problem) = match current_cap(workspace) {
        Ok(RunCap::Unset) => ("unset", None, None),
        Ok(RunCap::Unlimited) => ("unlimited", None, None),
        Ok(RunCap::Usd(v)) => ("capped", Some(v), None),
        Err(e) => ("unset", None, Some(e)),
    };
    let rs = crate::runner::load_run_state(workspace).ok().flatten();
    let spent = rs
        .as_ref()
        .map_or(0.0, |s| crate::runner::run_spent_micro(s) as f64 / 1e6);
    let paused_at_cap = rs.as_ref().is_some_and(|s| {
        s.status == crate::runner::RunStatus::Paused
            && s.events
                .iter()
                .rev()
                .take(5)
                .any(|e| e.event_type == "spend_cap")
    });
    BudgetView {
        enabled,
        mode: mode.to_string(),
        cap_usd: cap,
        spent_usd: round2(spent),
        run_override_usd: rs.as_ref().and_then(|s| s.max_run_usd_override),
        paused_at_cap: enabled && paused_at_cap,
        raise_to_usd: raise_target(workspace),
        proposal: state.proposal.filter(|_| enabled),
        requests: state
            .requests
            .into_iter()
            .filter(|r| enabled && r.status == RequestStatus::Pending)
            .collect(),
        problem,
    }
}

/// What is spent, what the rest of the plan should cost and the total that adds up to, for the
/// cost panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostProjection {
    pub spent_usd: f64,
    /// The estimate for the slices, milestones and acceptance still to do.
    pub remaining_usd: f64,
    pub projected_total_usd: f64,
    pub low_usd: f64,
    pub high_usd: f64,
    pub remaining_slices: u32,
    /// `history` or `defaults` (see [`BaselineEstimate::source`]).
    pub source: String,
    pub price_basis: Option<String>,
}

/// The cost still to come, from the plan's unfinished slices and milestones, priced from the
/// run's history or the defaults and (when given) real prices. `None` with cost tracking off, or
/// when there is no plan.
pub fn projection(
    workspace: &Path,
    cfg: &PrismConfig,
    prices: Option<&crate::pricing::PriceBook>,
) -> Option<CostProjection> {
    if !cfg.budget_enabled() {
        return None;
    }
    let dag = TicketDag::load_from_file(crate::runner::default_dag_path(workspace)).ok()?;
    let mut rest = dag.clone();
    rest.tickets.retain(|t| !t.status.is_done());
    rest.milestones
        .retain(|m| !m.required_tickets.is_empty() && !m.vision_e2e_passed);
    let defaults = Defaults::load(workspace);
    let e = baseline_estimate_priced(workspace, &rest, &defaults, None, Some(cfg), prices);
    let spent = spent_usd(workspace);
    Some(CostProjection {
        spent_usd: round2(spent),
        remaining_usd: e.total_usd,
        projected_total_usd: round2(spent + e.total_usd),
        low_usd: round2(spent + e.low_usd),
        high_usd: round2(spent + e.high_usd),
        remaining_slices: rest.tickets.len() as u32,
        source: e.source,
        price_basis: e.price_basis,
    })
}

/// `prism status` / `prism budget show` wording of the spend line.
pub fn spend_line(spent: f64, cap: RunCap, over_override: Option<f64>) -> String {
    let (cap_text, reached) = match over_override.map(|v| RunCap::from_raw(Some(v))) {
        Some(Ok(RunCap::Usd(v))) => (
            format!("of ${v:.2} (this run only: `--max-usd`)"),
            spent >= v,
        ),
        Some(Ok(RunCap::Unlimited)) => {
            ("(no cap, this run only: `--max-usd -1`)".to_string(), false)
        }
        _ => match cap {
            RunCap::Usd(v) => (format!("of ${v:.2} (`[runner] max_run_usd`)"), spent >= v),
            RunCap::Unlimited => ("(no cap)".to_string(), false),
            RunCap::Unset => ("(no cap set)".to_string(), false),
        },
    };
    format!(
        "Spend: ${spent:.2} {cap_text}{}",
        if reached {
            "; the cap is reached: `prism budget raise` (or `prism budget set <usd>`), then `prism resume`"
        } else {
            ""
        }
    )
}
