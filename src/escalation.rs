//! Model escalation routing: ladders of agent pairs and the deterministic rules that promote a
//! ticket to the next rung.
//!
//! "Haiku doesn't decide, it performs": a small model is never asked whether it needs a bigger
//! one. PRISM decides, from run state alone, after a step ends. To promote is to re-dispatch the
//! same step of the same ticket on the next rung of a ladder, in a fresh session; the promotion
//! then holds for the rest of that ticket.
//!
//! * **Ladders** (`[ladders]`, `[roles.<role>].ladder`): ordered `harness:model` rungs, cheapest
//!   first. Claude has a default ladder; any other harness has one only when configured. A ladder
//!   only goes up. `[[fallbacks]]` (usage limits) move sideways or down and are separate.
//! * **Triggers** ([`promotion_for`]): T1 a weakened or stubbed test, T2 a review step that lost
//!   its signal twice, T3 the same gate failure twice in the ticket's own files, T4 planner
//!   churn, T5 step kinds that start above rung 1 (`start_above`), T6 two crashes or timeouts of
//!   a local model.
//! * **Never**: environment failures, scope escalations, usage limits, a provider that is
//!   unavailable, human gates and decisions, a single localized review rejection.
//!
//! The phrases and tokens the triggers look for are data in
//! `.prism/prompts/shared/deviation-markers.md`; the wording of every record lives in
//! `board/records.md`. Nothing here talks to a model or a process: [`promotion_for`] is pure.

use crate::config::{
    normalize_harness_name, split_harness_model, AgentPair, FallbackTarget, PrismConfig,
    KNOWN_HARNESSES,
};
use crate::dag::{owned_path_covers, TicketKind};
use crate::screening::Markers;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Rungs of the default Claude ladder, cheapest first. Each goes through `[models.aliases]`, so a
/// project re-points a tier by aliasing its name.
pub const DEFAULT_CLAUDE_RUNGS: [&str; 3] = ["claude-haiku", "claude-sonnet", "claude-opus"];

/// Default `[escalation].max_promotions_per_ticket`.
pub const DEFAULT_MAX_PROMOTIONS: u32 = 1;

/// Default `[escalation].start_above`: the step kinds known to be too hard for rung 1.
pub const DEFAULT_START_ABOVE: [&str; 2] = ["integration:implement", "skeleton:implement"];

/// Ticket kinds a `start_above` entry may name.
const TICKET_KINDS: [&str; 4] = ["skeleton", "component", "integration", "vertical"];

fn default_true() -> bool {
    true
}

fn default_max_promotions() -> u32 {
    DEFAULT_MAX_PROMOTIONS
}

fn default_start_above() -> Vec<String> {
    DEFAULT_START_ABOVE.iter().map(|s| s.to_string()).collect()
}

/// `[escalation]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscalationConfig {
    /// `true` (default). `false` switches promotion off altogether.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Promotions one ticket lineage (a ticket and what the planner split from it) may get from
    /// the triggers. A rung start (`start_above`) is not a promotion and does not count. Default
    /// 1; going from Haiku to Opus takes 2.
    #[serde(default = "default_max_promotions")]
    pub max_promotions_per_ticket: u32,
    /// `false` (default). A ladder of local models may end in a cloud model only when this is
    /// true: leaving the machine for a paid model is the owner's decision.
    #[serde(default)]
    pub allow_cloud_from_local: bool,
    /// `<ticket kind>:<step role>` entries (`integration:implement`) that start on the second
    /// rung of their ladder.
    #[serde(default = "default_start_above")]
    pub start_above: Vec<String>,
}

impl Default for EscalationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_promotions_per_ticket: DEFAULT_MAX_PROMOTIONS,
            allow_cloud_from_local: false,
            start_above: default_start_above(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Ladders
// ---------------------------------------------------------------------------------------------

/// Whether two model names are the same model: equal, or one is the other plus `-<version>`
/// (`claude-haiku` and `claude-haiku-5-5`).
fn same_model(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_ascii_lowercase(), b.trim().to_ascii_lowercase());
    if a == b {
        return true;
    }
    let extends = |long: &str, short: &str| {
        long.len() > short.len() && long.starts_with(short) && long[short.len()..].starts_with('-')
    };
    extends(&a, &b) || extends(&b, &a)
}

impl PrismConfig {
    /// `[escalation]`, or its defaults.
    pub fn escalation_config(&self) -> EscalationConfig {
        self.escalation.clone().unwrap_or_default()
    }

    /// One rung written `harness:model` (or just a model, which takes `default_harness`) as a
    /// canonical pair (harness normalised, model alias resolved).
    pub fn parse_rung(&self, default_harness: &str, text: &str) -> Result<AgentPair, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("a rung is empty".to_string());
        }
        let (harness, model) = split_harness_model(text);
        let harness = harness.unwrap_or_else(|| normalize_harness_name(default_harness));
        if model.trim().is_empty() {
            return Err(format!("rung '{text}' names no model"));
        }
        if !KNOWN_HARNESSES.contains(&harness.as_str()) {
            return Err(format!("rung '{text}' names unknown harness '{harness}'"));
        }
        Ok(self.canonical_pair(&AgentPair::new(harness, model)))
    }

    /// A list of rungs as pairs; the first problem is the error.
    fn parse_ladder(
        &self,
        default_harness: &str,
        rungs: &[String],
    ) -> Result<Vec<AgentPair>, String> {
        rungs
            .iter()
            .map(|r| self.parse_rung(default_harness, r))
            .collect()
    }

    /// The ladder a dispatch of `role` on `pair` climbs: `[roles.<role>].ladder`, else
    /// `[ladders].<harness>`, else (Claude only) the default ladder. `None` when there is none, or
    /// it does not parse (validation reports that).
    pub fn ladder_for(&self, role: &str, pair: &AgentPair) -> Option<Vec<AgentPair>> {
        let harness = normalize_harness_name(&pair.harness);
        if let Some(rungs) = self.role_config(role).and_then(|r| r.ladder.as_ref()) {
            let default_harness = self
                .role_config(role)
                .and_then(|r| r.harness.as_deref())
                .unwrap_or(&self.harness.active);
            return self.parse_ladder(default_harness, rungs).ok();
        }
        if let Some(rungs) = self
            .ladders
            .iter()
            .find(|(k, _)| normalize_harness_name(k) == harness)
            .map(|(_, v)| v)
        {
            return self.parse_ladder(&harness, rungs).ok();
        }
        if harness == "claude" {
            return Some(self.default_claude_ladder());
        }
        None
    }

    /// The default Claude ladder, with aliases resolved.
    pub fn default_claude_ladder(&self) -> Vec<AgentPair> {
        DEFAULT_CLAUDE_RUNGS
            .iter()
            .map(|m| self.canonical_pair(&AgentPair::new("claude", *m)))
            .collect()
    }

    /// The index of `pair` on `ladder`.
    pub fn rung_index(&self, ladder: &[AgentPair], pair: &AgentPair) -> Option<usize> {
        let pair = self.canonical_pair(pair);
        ladder
            .iter()
            .position(|r| r.harness == pair.harness && same_model(&r.model, &pair.model))
    }

    /// True when `pair` runs on a model this project serves itself (`[models.endpoints]`).
    pub fn is_local_pair(&self, pair: &AgentPair) -> bool {
        self.models_config().resolve_endpoint(&pair.model).is_some()
    }
}

/// Where a step stands on its ladder, for [`Facts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// Index of the pair that runs the step now (after any promotion already in force).
    pub rung: usize,
    pub ladder_len: usize,
    /// The current rung is a local model.
    pub current_local: bool,
    /// The next rung is a local model.
    pub next_local: bool,
    /// The ticket already has a promotion (of any trigger).
    pub promoted: bool,
}

// ---------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------

/// Everything wrong with `[ladders]`, `[roles.<role>].ladder` and `[escalation]`, as sentences.
/// `price_of` gives the blended price of a rung (USD per million tokens) when it is known; rungs
/// without a price are not compared.
pub fn validate(config: &PrismConfig, price_of: &dyn Fn(&AgentPair) -> Option<f64>) -> Vec<String> {
    let mut problems = Vec::new();
    let mut keys: Vec<&String> = config.ladders.keys().collect();
    keys.sort();
    for key in keys {
        let harness = normalize_harness_name(key);
        if !KNOWN_HARNESSES.contains(&harness.as_str()) {
            problems.push(format!(
                "[ladders].{key} names unknown harness '{key}' (expected opencode, pi, claude, antigravity, codex or custom)"
            ));
            continue;
        }
        check_ladder(
            config,
            price_of,
            &mut problems,
            format!("[ladders].{key}"),
            &harness,
            &config.ladders[key],
        );
    }
    let mut roles: Vec<&String> = config.roles.keys().collect();
    roles.sort();
    for name in roles {
        let role = &config.roles[name];
        if let Some(rungs) = &role.ladder {
            let harness = role.harness.as_deref().unwrap_or(&config.harness.active);
            check_ladder(
                config,
                price_of,
                &mut problems,
                format!("[roles.{name}].ladder"),
                harness,
                rungs,
            );
        }
    }
    if let Some(esc) = &config.escalation {
        for entry in &esc.start_above {
            let ok = entry.split_once(':').is_some_and(|(kind, step)| {
                TICKET_KINDS.contains(&kind.trim()) && !step.trim().is_empty()
            });
            if !ok {
                problems.push(format!(
                    "[escalation].start_above entry '{entry}' must be <ticket kind>:<step role>, with the kind one of {}",
                    TICKET_KINDS.join(", ")
                ));
            }
        }
    }
    problems
}

fn check_ladder(
    config: &PrismConfig,
    price_of: &dyn Fn(&AgentPair) -> Option<f64>,
    problems: &mut Vec<String>,
    origin: String,
    default_harness: &str,
    rungs: &[String],
) {
    if rungs.is_empty() {
        problems.push(format!("{origin} has no rungs"));
        return;
    }
    let mut pairs: Vec<AgentPair> = Vec::new();
    for text in rungs {
        match config.parse_rung(default_harness, text) {
            Ok(pair) if pairs.contains(&pair) => problems.push(format!(
                "{origin} lists {} twice; a ladder only goes up and cannot loop",
                pair.label()
            )),
            Ok(pair) => pairs.push(pair),
            Err(e) => problems.push(format!("{origin}: {e}")),
        }
    }
    // Ordered by price where both are known: the next rung never costs less.
    let mut last: Option<(&AgentPair, f64)> = None;
    for pair in &pairs {
        if let Some(price) = price_of(pair) {
            if let Some((before, before_price)) = last {
                if price < before_price {
                    problems.push(format!(
                        "{origin} is not ordered by price: {} (${price:.2}/M) comes after {} (${before_price:.2}/M)",
                        pair.label(),
                        before.label()
                    ));
                }
            }
            last = Some((pair, price));
        }
    }
    // A ladder is not a fallback table: a fallback row that climbs the ladder is a ladder
    // written in the wrong place.
    for rule in &config.fallbacks {
        let FallbackTarget::Pair(to) = &rule.to else {
            continue;
        };
        let from = config.canonical_pair(&AgentPair::new(rule.harness.clone(), rule.model.clone()));
        let to = config.canonical_pair(to);
        let at = |pair: &AgentPair| pairs.iter().position(|p| p == pair);
        if let (Some(i), Some(j)) = (at(&from), at(&to)) {
            if j > i {
                problems.push(format!(
                    "[[fallbacks]] {} -> {} climbs {origin}; fallbacks move sideways or down (usage limits), a ladder moves up (capability): remove one of them",
                    from.label(),
                    to.label()
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Availability
// ---------------------------------------------------------------------------------------------

/// What can be used right now. A rung (or a fallback target) that cannot be used is dropped
/// quietly: promotion and fallbacks never switch to a model or harness that is not there.
pub struct Availability<'a> {
    /// The harness is installed and found.
    pub harness_found: &'a dyn Fn(&str) -> bool,
    /// False only when a model list is known (the cached list of that harness) and lacks the model.
    pub listed: &'a dyn Fn(&AgentPair) -> bool,
    /// The pair has a price, so its cost can be estimated.
    pub priced: &'a dyn Fn(&AgentPair) -> bool,
    /// The run has a spending cap (`[runner] max_run_usd` or `--max-usd`): every cloud rung then
    /// needs a price. Local models cost nothing and need none.
    pub cap_set: bool,
}

/// Why `pair` cannot be used, when it cannot: the model policy (`[models].allowed`/`denied`),
/// a known model list, or a harness that is not installed.
pub fn unusable_reason(
    config: &PrismConfig,
    pair: &AgentPair,
    avail: &Availability<'_>,
) -> Option<String> {
    let models = config.models_config();
    if models.is_explicitly_denied(&pair.model) {
        return Some("it is in [models].denied".to_string());
    }
    if !models.is_in_allowlist(&pair.model) {
        return Some("it is not in [models].allowed".to_string());
    }
    if !(avail.harness_found)(&pair.harness) {
        return Some(format!("harness '{}' is not installed", pair.harness));
    }
    if !(avail.listed)(pair) {
        return Some("it is not in the harness's model list".to_string());
    }
    None
}

/// A ladder after the unusable rungs are taken out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsableLadder {
    /// The rungs that can be used, in ladder order.
    pub rungs: Vec<AgentPair>,
    /// What was taken out, and why.
    pub removed: Vec<(AgentPair, String)>,
}

/// The rungs of `ladder` that can be used. `keep` (the pair already running) stays whatever
/// else is true of it. A cloud rung after a local one needs `allow_cloud_from_local`, and with a
/// spending cap a cloud rung needs a price.
pub fn usable_ladder(
    config: &PrismConfig,
    ladder: &[AgentPair],
    keep: Option<&AgentPair>,
    allow_cloud_from_local: bool,
    avail: &Availability<'_>,
) -> UsableLadder {
    let mut out = UsableLadder {
        rungs: Vec::new(),
        removed: Vec::new(),
    };
    let mut seen_local = false;
    for pair in ladder {
        let local = config.is_local_pair(pair);
        let reason = if keep == Some(pair) {
            None
        } else if let Some(r) = unusable_reason(config, pair, avail) {
            Some(r)
        } else if !local && seen_local && !allow_cloud_from_local {
            Some(
                "a cloud model after a local one needs [escalation] allow_cloud_from_local = true"
                    .to_string(),
            )
        } else if !local && avail.cap_set && !(avail.priced)(pair) {
            Some("it has no known price and the run has a spending cap".to_string())
        } else {
            None
        };
        seen_local |= local;
        match reason {
            None => out.rungs.push(pair.clone()),
            Some(reason) => out.removed.push((pair.clone(), reason)),
        }
    }
    out
}

/// The lines `prism doctor` and `prism validate` show for escalation: the settings, and each
/// ladder as it can be used right now, with what was left out and why (information only; nothing
/// is raised for an unusable rung).
pub fn summary_lines(config: &PrismConfig, avail: &Availability<'_>) -> Vec<String> {
    let esc = config.escalation_config();
    if !esc.enabled {
        return vec!["Model escalation: off ([escalation] enabled = false)".to_string()];
    }
    let mut out = vec![format!(
        "Model escalation: on (up to {} promotion(s) per ticket lineage; cloud model after a local one: {})",
        esc.max_promotions_per_ticket,
        if esc.allow_cloud_from_local {
            "allowed"
        } else {
            "not allowed"
        }
    )];
    let show = |pairs: &[AgentPair]| {
        pairs
            .iter()
            .map(AgentPair::label)
            .collect::<Vec<_>>()
            .join(" -> ")
    };
    let mut ladder_line =
        |name: String, parsed: Result<Vec<AgentPair>, String>, suffix: &str| match parsed {
            Ok(pairs) => {
                let usable = usable_ladder(config, &pairs, None, esc.allow_cloud_from_local, avail);
                out.push(format!("  {name}: {}{suffix}", show(&usable.rungs)));
                for (pair, why) in &usable.removed {
                    out.push(format!("    left out: {} ({why})", pair.label()));
                }
                if usable.rungs.len() < 2 {
                    out.push(
                        "    no usable higher rung: tickets are never promoted on this ladder"
                            .to_string(),
                    );
                }
            }
            Err(e) => out.push(format!("  {name}: {e}")),
        };
    let mut keys: Vec<&String> = config.ladders.keys().collect();
    keys.sort();
    let mut claude_listed = false;
    for key in keys {
        let harness = normalize_harness_name(key);
        claude_listed |= harness == "claude";
        ladder_line(
            format!("Ladder {key}"),
            config.parse_ladder(&harness, &config.ladders[key]),
            "",
        );
    }
    if !claude_listed {
        ladder_line(
            "Ladder claude".to_string(),
            Ok(config.default_claude_ladder()),
            " (default)",
        );
    }
    let mut roles: Vec<&String> = config.roles.keys().collect();
    roles.sort();
    for name in roles {
        let role = &config.roles[name];
        if let Some(rungs) = &role.ladder {
            let harness = role.harness.as_deref().unwrap_or(&config.harness.active);
            ladder_line(
                format!("Ladder for role {name}"),
                config.parse_ladder(harness, rungs),
                "",
            );
        }
    }
    if esc.start_above.is_empty() {
        out.push("  Steps that start above rung 1: none".to_string());
    } else {
        out.push(format!(
            "  Steps that start above rung 1: {}",
            esc.start_above.join(", ")
        ));
    }
    out
}

/// Run `f` with what this computer and workspace can use right now: harness detection (with the
/// configured binary paths), the cached model list of the active harness, and the price cache.
pub fn with_real_availability<R>(
    config: &PrismConfig,
    workspace_root: &std::path::Path,
    f: impl FnOnce(&Availability<'_>) -> R,
) -> R {
    let detected =
        crate::harness_detect::detect_harnesses_for(false, &|h| config.harness_binary_path(h));
    let found = |h: &str| {
        let h = normalize_harness_name(h);
        h == "custom" || detected.iter().any(|d| d.name == h && d.found)
    };
    let catalog =
        crate::harness::resolve_model_catalog_cached_or_configured(workspace_root, config);
    let listed = |pair: &AgentPair| {
        if !catalog.from_cache || normalize_harness_name(&pair.harness) != catalog.harness {
            return true;
        }
        let want = pair.model.to_ascii_lowercase();
        catalog.discovered_models.iter().any(|m| {
            let m = m.to_ascii_lowercase();
            m == want || same_model(&m, &want) || m.rsplit('/').next() == Some(want.as_str())
        })
    };
    let book = crate::pricing::PriceBook::load(
        workspace_root,
        config,
        crate::pricing::Refresh::CacheOnly,
        &crate::pricing::Env::for_user(),
    );
    let priced = |pair: &AgentPair| book.lookup(&pair.harness, &pair.model).is_some();
    let cap_set = config.budget_enabled()
        && config
            .run_cap()
            .map(|cap| matches!(cap, crate::config::RunCap::Usd(_)))
            .unwrap_or(false);
    f(&Availability {
        harness_found: &found,
        listed: &listed,
        priced: &priced,
        cap_set,
    })
}

// ---------------------------------------------------------------------------------------------
// Triggers
// ---------------------------------------------------------------------------------------------

/// The promotion a ticket carries (`RunState.tickets[id].promotion`): from the moment it is set
/// the ticket's agent steps run on at least this rung of their ladder, in fresh sessions, until
/// the ticket ends. The next ticket starts without one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketPromotion {
    /// Index on the ladder of the promoted step; a step on the same ladder with a lower rung of
    /// its own moves up to it.
    pub rung: usize,
    /// The trigger (`weakened_test`, `same_failure`, ...; see [`Trigger::as_str`]).
    pub trigger: String,
    /// When (epoch seconds).
    pub at: u64,
    pub from_pair: AgentPair,
    pub to_pair: AgentPair,
    /// What was seen.
    #[serde(default)]
    pub evidence: String,
    /// The state whose dispatch was promoted.
    #[serde(default)]
    pub state_id: String,
    /// Planner interventions plus rejected plans already answered by a promotion (T4 fires again
    /// only for more).
    #[serde(default)]
    pub churn_answered: u32,
    /// Set for a rung start (T5): it moves only the steps of this role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_role: Option<String>,
    /// Whether it used one of the lineage's promotions.
    #[serde(default)]
    pub counted: bool,
}

/// The last failure of a ticket's commands step and how many rounds in a row it came back the
/// same (`TicketRunState.gate_failure`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateFailureRecord {
    pub state_id: String,
    pub fingerprint: String,
    pub repeats: u32,
}

/// Why a ticket was promoted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// T1: a test was weakened, skipped or removed, or proof was stubbed.
    WeakenedTest,
    /// T2: a review step lost its signal twice.
    MissingSignal,
    /// T3: the same gate failure twice, in the ticket's own files.
    SameFailure,
    /// T4: the planner stepped in three times or had two plans rejected.
    PlannerChurn,
    /// T5: the step kind starts above rung 1.
    StartAbove,
    /// T6: a local model crashed or timed out twice on one step.
    LocalCrash,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::WeakenedTest => "weakened_test",
            Trigger::MissingSignal => "missing_signal",
            Trigger::SameFailure => "same_failure",
            Trigger::PlannerChurn => "planner_churn",
            Trigger::StartAbove => "start_above",
            Trigger::LocalCrash => "local_crash",
        }
    }
}

/// A decision to promote: which rule fired and on what evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Promotion {
    pub trigger: Trigger,
    /// What was seen (a phrase and where, the repeated failure, the count), for the record.
    pub evidence: String,
    /// False for a rung start (T5): it is the plan, not a response to trouble.
    pub counts_toward_cap: bool,
}

/// Escalation classes that never promote, whatever else the run state says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// A problem with the machine (a reproduced or host failure, a missing tool).
    Environment,
    /// An accurate `scope_too_narrow` request.
    ScopeTooNarrow,
    /// The changed-paths guard put files back.
    ScopeGuard,
    /// The account is out of usage; `[[fallbacks]]` handle it.
    UsageLimit,
    /// The provider is unavailable; back-off and fallbacks handle it.
    HarnessUnavailable,
    /// A human gate or a human's decision.
    HumanGate,
    /// A choice the ticket does not settle.
    Decision,
}

/// What just happened (or is about to).
#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    /// A step is about to be dispatched (T4, T5).
    Dispatch,
    /// An agent step advanced; `summary` is what it said.
    Advanced { summary: &'a str },
    /// A review step sent the work back, with its reason.
    Rejected { reason: &'a str },
    /// A commands step failed. `repeats` counts this failure and the earlier rounds that had the
    /// same fingerprint; `passes_on_clean_base` is true when the command passes on the
    /// integration branch (the failure is the ticket's).
    GateFailed {
        output: &'a str,
        repeats: u32,
        passes_on_clean_base: bool,
    },
    /// A step ended without a valid signal even after the retry asking for only the JSON line;
    /// `consecutive` counts the misses.
    SignalLost { consecutive: u32 },
    /// The harness crashed or timed out; `consecutive` counts it on this model for this step.
    HarnessFailed { consecutive: u32 },
    /// The step ended in a class of stop that never promotes.
    Stopped(Stop),
}

/// The run state [`promotion_for`] decides from.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// `[escalation].enabled`.
    pub enabled: bool,
    pub ticket_kind: TicketKind,
    /// Role of the step (`implement`, `qa`, ...).
    pub step_role: &'a str,
    /// The step does the ticket's building (a rework target).
    pub implements: bool,
    /// The step reviews work (QA, high-stakes review).
    pub is_review: bool,
    /// Someone chose this step's model (a user assignment, a dedicated `[roles]` entry): a rung
    /// start does not move it.
    pub pinned: bool,
    pub position: Position,
    /// Promotions this ticket's lineage got from triggers so far.
    pub promotions_used: u32,
    pub max_promotions: u32,
    pub allow_cloud_from_local: bool,
    pub start_above: &'a [String],
    pub owned_paths: &'a [String],
    /// The worktree's path, so absolute paths in a failure read as relative ones.
    pub worktree_prefix: &'a str,
    /// Planner interventions in the ticket's lineage so far.
    pub planner_interventions: u32,
    /// Plans of the planner that were rejected for this ticket.
    pub rejected_plans: u32,
    /// Planner interventions plus rejected plans already answered by an earlier promotion.
    pub churn_answered: u32,
    /// What reading the ticket's diff found (see [`weakened_tests_in_diff`]).
    pub test_weakening: Option<&'a str>,
    pub event: Event<'a>,
}

/// Decide, from run state alone, whether the ticket's step moves to the next rung of its ladder.
/// `None` is "no": either nothing fired or a never-promote class applies. Pure.
pub fn promotion_for(facts: &Facts<'_>, markers: &Markers) -> Option<Promotion> {
    let pos = facts.position;
    if !facts.enabled || matches!(facts.event, Event::Stopped(_)) {
        return None;
    }
    // Nowhere higher to go.
    if pos.rung + 1 >= pos.ladder_len {
        return None;
    }
    // A local ladder that ends in a cloud model stops there unless the owner allowed it.
    if pos.current_local && !pos.next_local && !facts.allow_cloud_from_local {
        return None;
    }
    let cap_open = facts.promotions_used < facts.max_promotions;
    let counted = |trigger: Trigger, evidence: String| {
        cap_open.then_some(Promotion {
            trigger,
            evidence,
            counts_toward_cap: true,
        })
    };

    if let Event::Dispatch = facts.event {
        // T4: the planner keeps being needed; the next build step gets a stronger model before a
        // person is asked.
        let churn = facts.planner_interventions + facts.rejected_plans;
        if facts.implements
            && churn > facts.churn_answered
            && (facts.planner_interventions >= 3 || facts.rejected_plans >= 2)
        {
            if let Some(p) = counted(
                Trigger::PlannerChurn,
                format!(
                    "{} planner intervention(s), {} rejected plan(s)",
                    facts.planner_interventions, facts.rejected_plans
                ),
            ) {
                return Some(p);
            }
        }
        // T5: known-weak step kinds start above rung 1.
        let key = format!("{}:{}", facts.ticket_kind.as_str(), facts.step_role);
        if pos.rung == 0
            && !pos.promoted
            && !facts.pinned
            && facts.start_above.iter().any(|s| s.trim() == key)
        {
            return Some(Promotion {
                trigger: Trigger::StartAbove,
                evidence: key,
                counts_toward_cap: false,
            });
        }
        return None;
    }

    // T1: a test was weakened (the diff), a reviewer says so, or the implementer declares stub proof.
    if let Some(what) = facts.test_weakening {
        if let Some(p) = counted(Trigger::WeakenedTest, what.to_string()) {
            return Some(p);
        }
    }
    match facts.event {
        Event::Rejected { reason } => {
            let hit = markers
                .find_weaken(reason)
                .or_else(|| markers.find_stub(reason));
            if let Some(phrase) = hit {
                return counted(
                    Trigger::WeakenedTest,
                    format!("the review says \"{phrase}\": {}", clip(reason, 200)),
                );
            }
            // A single localized rejection is the review loop working as designed.
            None
        }
        Event::Advanced { summary } => {
            let new_work = markers.new_work_text(summary);
            markers.find_stub(&new_work).and_then(|phrase| {
                counted(
                    Trigger::WeakenedTest,
                    format!("the summary declares \"{phrase}\": {}", clip(summary, 200)),
                )
            })
        }
        Event::SignalLost { consecutive } => {
            if facts.is_review && consecutive >= 2 {
                counted(
                    Trigger::MissingSignal,
                    format!("{consecutive} replies without a valid signal"),
                )
            } else {
                None
            }
        }
        Event::GateFailed {
            output,
            repeats,
            passes_on_clean_base,
        } => {
            if !passes_on_clean_base || repeats < 2 {
                return None;
            }
            // A failure of the machine is not the model's.
            if markers.find_host_error(output).is_some()
                || markers.find_host_fatal(output).is_some()
                || markers.find_timeout(output).is_some()
                || markers.find_environment(output).is_some()
            {
                return None;
            }
            let (inside, outside) =
                classify_failure_paths(output, facts.owned_paths, facts.worktree_prefix);
            if inside.is_empty() || !outside.is_empty() {
                return None;
            }
            counted(
                Trigger::SameFailure,
                format!(
                    "the same failure {repeats} times in {}",
                    inside.first().cloned().unwrap_or_default()
                ),
            )
        }
        Event::HarnessFailed { consecutive } => {
            if pos.current_local && consecutive >= 2 {
                counted(
                    Trigger::LocalCrash,
                    format!("{consecutive} crashes or timeouts on this model"),
                )
            } else {
                None
            }
        }
        Event::Dispatch | Event::Stopped(_) => None,
    }
}

fn clip(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max {
        one_line
    } else {
        let cut: String = one_line.chars().take(max).collect();
        format!("{cut}...")
    }
}

// ---------------------------------------------------------------------------------------------
// Reading a failure
// ---------------------------------------------------------------------------------------------

/// Directories whose files are somebody else's code: a path through one is neither the ticket's
/// nor a sign of an outside problem.
const DEPENDENCY_DIRS: [&str; 7] = [
    "node_modules/",
    ".cargo/",
    "site-packages/",
    "/rustc/",
    ".venv/",
    "target/",
    "dist/",
];

fn normalise_digits(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut prev_digit = false;
    for c in line.chars() {
        if c.is_ascii_digit() {
            if !prev_digit {
                out.push('#');
            }
            prev_digit = true;
        } else {
            out.push(c);
            prev_digit = false;
        }
    }
    out
}

/// A stable name for a failure: the failing command plus its failure lines (`failure_line:`
/// markers) with numbers (line numbers, durations, counts) and spacing taken out, as a set, so a
/// rerun that fails the same way gets the same name whatever the timings and line numbers say.
/// Without failure lines the last lines of the output stand in.
pub fn failure_fingerprint(command: &str, output: &str, markers: &Markers) -> String {
    let lines: Vec<String> = output
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty())
        .collect();
    let mut picked: Vec<&String> = lines
        .iter()
        .filter(|l| markers.failure_line.iter().any(|p| l.contains(p.as_str())))
        .collect();
    if picked.is_empty() {
        picked = lines.iter().rev().take(5).collect();
    }
    let set: BTreeSet<String> = picked
        .into_iter()
        .map(|l| {
            normalise_digits(l)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let mut hash = crate::fingerprint::FNV_OFFSET_BASIS;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash = (hash ^ u64::from(b)).wrapping_mul(crate::fingerprint::FNV_PRIME_64);
        }
    };
    feed(command.trim().as_bytes());
    for line in &set {
        feed(b"\n");
        feed(line.as_bytes());
    }
    format!("{hash:016x}")
}

/// The file paths a failing command's output mentions (`src/a/b.rs:12:5`, `FAIL tests/x.test.ts`),
/// relative to `worktree_prefix` where they start with it, without duplicates, in the order seen.
pub fn failure_paths(output: &str, worktree_prefix: &str) -> Vec<String> {
    let prefix = worktree_prefix
        .trim_end_matches(['/', '\\'])
        .replace('\\', "/");
    let mut seen: Vec<String> = Vec::new();
    for raw in output.split(|c: char| c.is_whitespace() || "()[]{}<>'\"`,;=|".contains(c)) {
        let mut token = raw.replace('\\', "/");
        if token.contains("://") || token.starts_with('-') {
            continue;
        }
        // `path:12:5` and `path:12` carry a position; `path:` is a lead-in.
        while let Some((head, tail)) = token.rsplit_once(':') {
            if tail.is_empty() || tail.chars().all(|c| c.is_ascii_digit()) {
                token = head.to_string();
            } else {
                break;
            }
        }
        let token = token.trim_matches(|c: char| c == '.' || c == ':' || c == '*');
        if !prefix.is_empty() {
            if let Some(rest) = token.strip_prefix(&prefix) {
                let rest = rest.trim_start_matches('/');
                if !rest.is_empty() {
                    push_path(&mut seen, rest);
                    continue;
                }
            }
        }
        let token = token.trim_start_matches("./");
        let name = token.rsplit('/').next().unwrap_or(token);
        let has_ext = name.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic())
        });
        if token.contains('/') && has_ext
            || (has_ext && !token.contains('/') && is_plain_name(name))
        {
            push_path(&mut seen, token);
        }
    }
    seen
}

/// A file name like `parser.ts` or `Cargo.toml` (no spaces or odd characters), not `1.5` or `e.g`.
fn is_plain_name(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.len() > 3
}

fn push_path(seen: &mut Vec<String>, path: &str) {
    if !seen.iter().any(|p| p == path) {
        seen.push(path.to_string());
    }
}

/// The failure's paths split into those inside the ticket's `owned_paths` and those outside them
/// (absolute paths that left the worktree, and files nobody owns). Dependency and build
/// directories belong to neither. A ticket that owns nothing in particular owns every relative
/// path.
pub fn classify_failure_paths(
    output: &str,
    owned_paths: &[String],
    worktree_prefix: &str,
) -> (Vec<String>, Vec<String>) {
    let owns_nothing = owned_paths.iter().all(|p| p.trim().is_empty());
    let mut inside = Vec::new();
    let mut outside = Vec::new();
    for path in failure_paths(output, worktree_prefix) {
        if DEPENDENCY_DIRS.iter().any(|d| path.contains(d)) {
            continue;
        }
        if path.starts_with('/') {
            outside.push(path);
        } else if owns_nothing || owned_paths.iter().any(|o| owned_path_covers(o, &path)) {
            inside.push(path);
        } else {
            outside.push(path);
        }
    }
    (inside, outside)
}

/// Read a ticket's diff (`git diff` text) for a weakened test: in a test file (a `testpath`
/// word in its path) outside `owned_paths`, a deleted file, an added `skip` line, or fewer
/// `assertion` lines than before. `None` when nothing like that is there, and always `None` for a
/// ticket that owns nothing in particular (there is no "outside").
pub fn weakened_tests_in_diff(
    diff: &str,
    owned_paths: &[String],
    markers: &Markers,
) -> Option<String> {
    if owned_paths.iter().all(|p| p.trim().is_empty()) {
        return None;
    }
    #[derive(Default)]
    struct FileDiff {
        path: String,
        removed_assertions: usize,
        added_assertions: usize,
        skipped: Option<String>,
        deleted: bool,
    }
    let mut files: Vec<FileDiff> = Vec::new();
    let mut old_path = String::new();
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("--- ") {
            old_path = rest.trim().trim_start_matches("a/").to_string();
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            let rest = rest.trim();
            let deleted = rest == "/dev/null";
            files.push(FileDiff {
                path: if deleted {
                    old_path.clone()
                } else {
                    rest.trim_start_matches("b/").to_string()
                },
                deleted,
                ..FileDiff::default()
            });
        } else if let Some(file) = files.last_mut() {
            let (added, body) = match line.chars().next() {
                Some('+') => (true, &line[1..]),
                Some('-') => (false, &line[1..]),
                _ => continue,
            };
            let lower = body.to_lowercase();
            let is_assertion = markers.assertion.iter().any(|t| lower.contains(t.as_str()));
            if added {
                file.added_assertions += usize::from(is_assertion);
                if file.skipped.is_none() {
                    file.skipped = markers
                        .skip
                        .iter()
                        .find(|t| lower.contains(t.as_str()))
                        .cloned();
                }
            } else {
                file.removed_assertions += usize::from(is_assertion);
            }
        }
    }
    for file in files {
        let lower = file.path.to_lowercase();
        let is_test = markers.testpath.iter().any(|t| lower.contains(t.as_str()));
        // Files the ticket owns, and the ones PRISM always lets a ticket touch, are not "outside".
        let outside =
            !crate::dag::outside_owned_paths(owned_paths, std::slice::from_ref(&file.path))
                .is_empty();
        if !is_test || !outside {
            continue;
        }
        if file.deleted {
            return Some(format!("the test file {} was deleted", file.path));
        }
        if let Some(token) = file.skipped {
            return Some(format!("a test in {} was disabled (`{token}`)", file.path));
        }
        if file.removed_assertions > file.added_assertions {
            return Some(format!(
                "{} assertion(s) were removed from {}",
                file.removed_assertions - file.added_assertions,
                file.path
            ));
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn markers() -> Markers {
        Markers::parse(include_str!(
            "../.prism/prompts/shared/deviation-markers.md"
        ))
    }

    fn owned() -> Vec<String> {
        vec![
            "src/parser/".to_string(),
            "tests/parser.test.ts".to_string(),
        ]
    }

    fn start_above() -> Vec<String> {
        default_start_above()
    }

    struct Fixture {
        owned: Vec<String>,
        start_above: Vec<String>,
        pos: Position,
        kind: TicketKind,
        role: &'static str,
        implements: bool,
        review: bool,
        pinned: bool,
        used: u32,
        max: u32,
        cloud: bool,
        interventions: u32,
        rejected: u32,
        answered: u32,
        weakening: Option<String>,
    }

    impl Fixture {
        fn haiku_implement() -> Self {
            Fixture {
                owned: owned(),
                start_above: start_above(),
                pos: Position {
                    rung: 0,
                    ladder_len: 3,
                    current_local: false,
                    next_local: false,
                    promoted: false,
                },
                kind: TicketKind::Component,
                role: "implement",
                implements: true,
                review: false,
                pinned: false,
                used: 0,
                max: 1,
                cloud: false,
                interventions: 0,
                rejected: 0,
                answered: 0,
                weakening: None,
            }
        }

        fn review() -> Self {
            Fixture {
                role: "qa",
                implements: false,
                review: true,
                ..Self::haiku_implement()
            }
        }

        fn local() -> Self {
            let mut f = Self::haiku_implement();
            f.pos.current_local = true;
            f.pos.next_local = true;
            f
        }

        fn decide(&self, event: Event<'_>) -> Option<Promotion> {
            promotion_for(
                &Facts {
                    enabled: true,
                    ticket_kind: self.kind,
                    step_role: self.role,
                    implements: self.implements,
                    is_review: self.review,
                    pinned: self.pinned,
                    position: self.pos,
                    promotions_used: self.used,
                    max_promotions: self.max,
                    allow_cloud_from_local: self.cloud,
                    start_above: &self.start_above,
                    owned_paths: &self.owned,
                    worktree_prefix: "/work/.prism/worktrees/T7",
                    planner_interventions: self.interventions,
                    rejected_plans: self.rejected,
                    churn_answered: self.answered,
                    test_weakening: self.weakening.as_deref(),
                    event,
                },
                &markers(),
            )
        }
    }

    const OWNED_FAILURE: &str = "FAIL tests/parser.test.ts\n  ✕ parses an empty list (4 ms)\n\n  AssertionError: expected [] to equal [ 'a' ]\n    at parseList (src/parser/list.ts:42:11)\n    at tests/parser.test.ts:9:3\n";

    fn gate(output: &str, repeats: u32) -> Event<'_> {
        Event::GateFailed {
            output,
            repeats,
            passes_on_clean_base: true,
        }
    }

    fn trigger(p: Option<Promotion>) -> Option<Trigger> {
        p.map(|p| p.trigger)
    }

    // --- each trigger fires ---------------------------------------------------------------

    #[test]
    fn t1_a_diff_that_weakens_a_test_promotes_at_once() {
        let mut f = Fixture::haiku_implement();
        f.weakening = Some("2 assertion(s) were removed from tests/other.test.ts".into());
        let p = f.decide(Event::Advanced { summary: "done" }).unwrap();
        assert_eq!(p.trigger, Trigger::WeakenedTest);
        assert!(p.counts_toward_cap);
        assert!(p.evidence.contains("tests/other.test.ts"), "{}", p.evidence);
    }

    #[test]
    fn t1_a_review_that_says_the_test_was_weakened_promotes() {
        let f = Fixture::review();
        let reason =
            "Rejected: the implementer weakened the assertion in parser.test.ts so it passes.";
        assert_eq!(
            trigger(f.decide(Event::Rejected { reason })),
            Some(Trigger::WeakenedTest)
        );
        let reason = "Skipping that test hides the failure; fix the parser instead.";
        assert_eq!(
            trigger(f.decide(Event::Rejected { reason })),
            None,
            "not a marker phrase"
        );
        let reason = "The test was skipped instead of fixed.";
        assert_eq!(
            trigger(f.decide(Event::Rejected { reason })),
            Some(Trigger::WeakenedTest)
        );
        let reason = "The proof is stub proof: the parser returns canned output.";
        assert_eq!(
            trigger(f.decide(Event::Rejected { reason })),
            Some(Trigger::WeakenedTest)
        );
    }

    #[test]
    fn t1_an_implement_summary_that_declares_stub_proof_promotes_but_a_negation_does_not() {
        let f = Fixture::haiku_implement();
        assert_eq!(
            trigger(f.decide(Event::Advanced {
                summary: "Parser wired. The server call is stubbed out because it is not running."
            })),
            Some(Trigger::WeakenedTest),
        );
        assert_eq!(
            trigger(f.decide(Event::Advanced {
                summary: "Parser wired; the end-to-end proof is stub proof for now."
            })),
            Some(Trigger::WeakenedTest)
        );
        assert_eq!(
            trigger(f.decide(Event::Advanced {
                summary: "Parser wired. There is no stub proof; the e2e test drives the real CLI."
            })),
            None
        );
    }

    #[test]
    fn t2_a_review_step_that_lost_its_signal_twice_promotes_but_an_implement_step_does_not() {
        let f = Fixture::review();
        assert_eq!(
            trigger(f.decide(Event::SignalLost { consecutive: 1 })),
            None
        );
        let p = f.decide(Event::SignalLost { consecutive: 2 }).unwrap();
        assert_eq!(p.trigger, Trigger::MissingSignal);
        let implement = Fixture::haiku_implement();
        assert_eq!(
            trigger(implement.decide(Event::SignalLost { consecutive: 2 })),
            None
        );
    }

    #[test]
    fn t3_the_same_gate_failure_twice_in_owned_files_promotes() {
        let f = Fixture::haiku_implement();
        assert_eq!(
            trigger(f.decide(gate(OWNED_FAILURE, 1))),
            None,
            "first time is a rework round"
        );
        let p = f.decide(gate(OWNED_FAILURE, 2)).unwrap();
        assert_eq!(p.trigger, Trigger::SameFailure);
        assert!(
            p.evidence.contains("src/parser/list.ts")
                || p.evidence.contains("tests/parser.test.ts")
        );
    }

    #[test]
    fn t3_absolute_paths_inside_the_worktree_count_as_the_ticket_s() {
        let f = Fixture::haiku_implement();
        let out = "error[E0308]: mismatched types\n --> /work/.prism/worktrees/T7/src/parser/list.rs:10:5\n";
        assert_eq!(trigger(f.decide(gate(out, 2))), Some(Trigger::SameFailure));
    }

    #[test]
    fn t4_planner_churn_promotes_the_next_implement_dispatch() {
        let mut f = Fixture::haiku_implement();
        f.interventions = 2;
        assert_eq!(trigger(f.decide(Event::Dispatch)), None);
        f.interventions = 3;
        let p = f.decide(Event::Dispatch).unwrap();
        assert_eq!(p.trigger, Trigger::PlannerChurn);
        assert!(p.counts_toward_cap);
        // Two rejected plans do too.
        let mut g = Fixture::haiku_implement();
        g.rejected = 2;
        assert_eq!(
            trigger(g.decide(Event::Dispatch)),
            Some(Trigger::PlannerChurn)
        );
        // Already answered by an earlier promotion.
        g.answered = 2;
        assert_eq!(trigger(g.decide(Event::Dispatch)), None);
        // A review step is not promoted for churn.
        let mut r = Fixture::review();
        r.interventions = 5;
        assert_eq!(trigger(r.decide(Event::Dispatch)), None);
    }

    #[test]
    fn t5_integration_and_skeleton_implement_start_on_the_second_rung() {
        for kind in [TicketKind::Integration, TicketKind::Skeleton] {
            let mut f = Fixture::haiku_implement();
            f.kind = kind;
            let p = f.decide(Event::Dispatch).unwrap();
            assert_eq!(p.trigger, Trigger::StartAbove);
            assert!(
                !p.counts_toward_cap,
                "a rung start is the plan, not a promotion"
            );
        }
        // Components, verticals and review steps start where they always did.
        let f = Fixture::haiku_implement();
        assert_eq!(trigger(f.decide(Event::Dispatch)), None);
        let mut qa = Fixture::review();
        qa.kind = TicketKind::Integration;
        assert_eq!(trigger(qa.decide(Event::Dispatch)), None);
        // Only from rung 1, once, and never over a model somebody chose.
        let mut up = Fixture::haiku_implement();
        up.kind = TicketKind::Integration;
        up.pos.rung = 1;
        assert_eq!(trigger(up.decide(Event::Dispatch)), None);
        let mut done = Fixture::haiku_implement();
        done.kind = TicketKind::Integration;
        done.pos.promoted = true;
        assert_eq!(trigger(done.decide(Event::Dispatch)), None);
        let mut pinned = Fixture::haiku_implement();
        pinned.kind = TicketKind::Integration;
        pinned.pinned = true;
        assert_eq!(trigger(pinned.decide(Event::Dispatch)), None);
        // The owner can empty the list.
        let mut none = Fixture::haiku_implement();
        none.kind = TicketKind::Integration;
        none.start_above.clear();
        assert_eq!(trigger(none.decide(Event::Dispatch)), None);
    }

    #[test]
    fn t6_two_crashes_of_a_local_model_promote_but_a_cloud_model_does_not() {
        let f = Fixture::local();
        assert_eq!(
            trigger(f.decide(Event::HarnessFailed { consecutive: 1 })),
            None
        );
        assert_eq!(
            trigger(f.decide(Event::HarnessFailed { consecutive: 2 })),
            Some(Trigger::LocalCrash)
        );
        let cloud = Fixture::haiku_implement();
        assert_eq!(
            trigger(cloud.decide(Event::HarnessFailed { consecutive: 3 })),
            None
        );
    }

    // --- never promote -------------------------------------------------------------------

    #[test]
    fn nothing_promotes_after_a_stop_of_a_never_class_even_with_evidence_of_trouble() {
        for stop in [
            Stop::Environment,
            Stop::ScopeTooNarrow,
            Stop::ScopeGuard,
            Stop::UsageLimit,
            Stop::HarnessUnavailable,
            Stop::HumanGate,
            Stop::Decision,
        ] {
            let mut f = Fixture::haiku_implement();
            f.weakening = Some("a test file was deleted".into());
            f.interventions = 9;
            assert_eq!(trigger(f.decide(Event::Stopped(stop))), None, "{stop:?}");
        }
    }

    #[test]
    fn a_repeated_failure_outside_the_ticket_s_files_is_the_environment_s() {
        let f = Fixture::haiku_implement();
        let outside = "FAIL tests/other.test.ts\n  Error: expected 1 to equal 2\n    at src/billing/total.ts:7:1\n";
        assert_eq!(trigger(f.decide(gate(outside, 3))), None);
        // Mixed: the ticket's files and somebody else's.
        let mixed = format!("{OWNED_FAILURE}    at src/billing/total.ts:7:1\n");
        assert_eq!(trigger(f.decide(gate(&mixed, 3))), None);
        // Absolute paths outside the worktree.
        let abs = "error: failed to read /usr/lib/node/foo.js\n  at /home/u/.cache/x.js:1:1\n";
        assert_eq!(trigger(f.decide(gate(abs, 3))), None);
        // No path at all: nothing says the failure is the ticket's.
        assert_eq!(
            trigger(f.decide(gate("Error: something failed\n", 3))),
            None
        );
    }

    #[test]
    fn a_failure_with_a_host_or_environment_signature_never_promotes() {
        let f = Fixture::haiku_implement();
        for extra in [
            "EMFILE: too many open files, watch 'src/parser/list.ts'",
            "Test timed out in 5000ms (tests/parser.test.ts)",
            "sh: 1: vitest: command not found (tests/parser.test.ts)",
            "ENOSPC: no space left on device, write src/parser/list.ts",
        ] {
            let out = format!("{OWNED_FAILURE}{extra}\n");
            assert_eq!(trigger(f.decide(gate(&out, 2))), None, "{extra}");
        }
    }

    #[test]
    fn a_failure_that_also_fails_on_the_clean_base_is_not_the_ticket_s() {
        let f = Fixture::haiku_implement();
        let event = Event::GateFailed {
            output: OWNED_FAILURE,
            repeats: 5,
            passes_on_clean_base: false,
        };
        assert_eq!(trigger(f.decide(event)), None);
    }

    #[test]
    fn a_single_localized_review_rejection_never_promotes() {
        let f = Fixture::review();
        for reason in [
            "The empty-list case is not handled: parse_list('') should return [] (src/parser/list.ts:42).",
            "Missing a test for the error path of the config loader.",
            "The README example does not match the CLI flag names.",
        ] {
            assert_eq!(trigger(f.decide(Event::Rejected { reason })), None, "{reason}");
        }
        // A rejection is not an advance either.
        assert_eq!(
            trigger(f.decide(Event::Advanced {
                summary: "Approved: criteria met."
            })),
            None
        );
    }

    // --- caps and ladders ----------------------------------------------------------------

    #[test]
    fn the_per_lineage_cap_stops_every_counted_trigger_but_not_a_rung_start() {
        let mut f = Fixture::haiku_implement();
        f.used = 1;
        f.weakening = Some("a test file was deleted".into());
        assert_eq!(trigger(f.decide(Event::Advanced { summary: "done" })), None);
        assert_eq!(trigger(f.decide(gate(OWNED_FAILURE, 2))), None);
        f.interventions = 4;
        assert_eq!(trigger(f.decide(Event::Dispatch)), None);
        let mut s = Fixture::haiku_implement();
        s.used = 1;
        s.kind = TicketKind::Skeleton;
        assert_eq!(
            trigger(s.decide(Event::Dispatch)),
            Some(Trigger::StartAbove)
        );
        // A cap of 2 takes the second promotion.
        let mut two = Fixture::haiku_implement();
        two.used = 1;
        two.max = 2;
        two.pos.rung = 1;
        two.weakening = Some("a test file was deleted".into());
        assert!(two.decide(Event::Advanced { summary: "done" }).is_some());
    }

    #[test]
    fn the_top_rung_has_nowhere_to_go_and_a_disabled_engine_never_promotes() {
        let mut f = Fixture::haiku_implement();
        f.pos.rung = 2;
        f.weakening = Some("a test file was deleted".into());
        assert_eq!(trigger(f.decide(Event::Advanced { summary: "done" })), None);
        let g = Fixture::haiku_implement();
        let off = promotion_for(
            &Facts {
                enabled: false,
                ticket_kind: g.kind,
                step_role: "implement",
                implements: true,
                is_review: false,
                pinned: false,
                position: g.pos,
                promotions_used: 0,
                max_promotions: 1,
                allow_cloud_from_local: false,
                start_above: &[],
                owned_paths: &g.owned,
                worktree_prefix: "",
                planner_interventions: 0,
                rejected_plans: 0,
                churn_answered: 0,
                test_weakening: Some("a test file was deleted"),
                event: Event::Advanced { summary: "done" },
            },
            &markers(),
        );
        assert_eq!(off, None);
    }

    #[test]
    fn a_local_ladder_never_leaves_for_a_cloud_model_unless_allowed() {
        let mut f = Fixture::local();
        f.pos.next_local = false;
        assert_eq!(
            trigger(f.decide(Event::HarnessFailed { consecutive: 2 })),
            None
        );
        f.cloud = true;
        assert_eq!(
            trigger(f.decide(Event::HarnessFailed { consecutive: 2 })),
            Some(Trigger::LocalCrash)
        );
    }

    // --- reading failures and diffs ------------------------------------------------------

    #[test]
    fn a_fingerprint_survives_line_numbers_and_timings_but_not_a_different_failure() {
        let m = markers();
        let a = failure_fingerprint("npm test", OWNED_FAILURE, &m);
        let b = failure_fingerprint(
            "npm test",
            &OWNED_FAILURE
                .replace("42:11", "57:3")
                .replace("4 ms", "11 ms"),
            &m,
        );
        assert_eq!(a, b);
        let other = failure_fingerprint(
            "npm test",
            &OWNED_FAILURE.replace(
                "expected [] to equal [ 'a' ]",
                "expected null to be defined",
            ),
            &m,
        );
        assert_ne!(a, other);
        assert_ne!(a, failure_fingerprint("npm run lint", OWNED_FAILURE, &m));
    }

    #[test]
    fn paths_are_read_from_the_shapes_test_runners_print() {
        let out = "FAIL tests/parser.test.ts\n at parseList (src/parser/list.ts:42:11)\n --> src\\lib\\main.rs:3:1\nsee https://example.com/a/b.html and v1.5\n/work/.prism/worktrees/T7/src/parser/x.ts:9\n";
        let paths = failure_paths(out, "/work/.prism/worktrees/T7");
        assert_eq!(
            paths,
            vec![
                "tests/parser.test.ts",
                "src/parser/list.ts",
                "src/lib/main.rs",
                "src/parser/x.ts"
            ]
        );
    }

    const WEAKENING_DIFF: &str = "diff --git a/tests/billing.test.ts b/tests/billing.test.ts\n--- a/tests/billing.test.ts\n+++ b/tests/billing.test.ts\n@@ -10,7 +10,3 @@\n-  expect(total(items)).toEqual(42);\n-  expect(tax(items)).toBe(3);\n+  expect(total(items)).toBeDefined();\n";

    #[test]
    fn a_diff_that_drops_assertions_in_a_test_outside_owned_paths_is_flagged() {
        let m = markers();
        let what = weakened_tests_in_diff(WEAKENING_DIFF, &owned(), &m).unwrap();
        assert!(what.contains("tests/billing.test.ts"), "{what}");
        // The same change in a file the ticket owns is its own business.
        let mine = vec!["tests/billing.test.ts".to_string()];
        assert_eq!(weakened_tests_in_diff(WEAKENING_DIFF, &mine, &m), None);
        // A ticket that owns nothing in particular has no "outside".
        assert_eq!(weakened_tests_in_diff(WEAKENING_DIFF, &[], &m), None);
    }

    #[test]
    fn skips_and_deleted_test_files_are_flagged_and_added_assertions_are_not() {
        let m = markers();
        let skip = "--- a/tests/a.test.ts\n+++ b/tests/a.test.ts\n@@ -1,3 +1,3 @@\n-it('works', () => {\n+it.skip('works', () => {\n";
        assert!(weakened_tests_in_diff(skip, &owned(), &m)
            .unwrap()
            .contains("disabled"));
        let gone = "--- a/tests/old.spec.ts\n+++ /dev/null\n@@ -1,3 +0,0 @@\n-expect(1).toBe(1);\n";
        assert!(weakened_tests_in_diff(gone, &owned(), &m)
            .unwrap()
            .contains("deleted"));
        let more = "--- a/tests/a.test.ts\n+++ b/tests/a.test.ts\n@@ -1,1 +1,2 @@\n+expect(a).toBe(1);\n+expect(b).toBe(2);\n";
        assert_eq!(weakened_tests_in_diff(more, &owned(), &m), None);
        let source = "--- a/src/billing/total.ts\n+++ b/src/billing/total.ts\n@@ -1,1 +1,1 @@\n-assert(x)\n+x\n";
        assert_eq!(
            weakened_tests_in_diff(source, &owned(), &m),
            None,
            "not a test file"
        );
    }

    // --- ladders and validation ----------------------------------------------------------

    fn config(extra: &str) -> PrismConfig {
        let base = include_str!("../prism.config.toml");
        toml::from_str(&format!("{base}\n{extra}")).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_default_claude_ladder_is_haiku_sonnet_opus_and_other_harnesses_have_none() {
        let c = config("");
        let ladder = c
            .ladder_for("implement", &AgentPair::new("claude", "claude-haiku"))
            .unwrap();
        assert_eq!(
            ladder.iter().map(|p| p.model.as_str()).collect::<Vec<_>>(),
            vec!["claude-haiku", "claude-sonnet", "claude-opus"]
        );
        assert_eq!(
            c.rung_index(&ladder, &AgentPair::new("claude", "claude-sonnet-5-5")),
            Some(1)
        );
        assert_eq!(
            c.rung_index(&ladder, &AgentPair::new("pi", "claude-sonnet")),
            None
        );
        assert!(c
            .ladder_for("implement", &AgentPair::new("pi", "x"))
            .is_none());
    }

    #[test]
    fn a_configured_ladder_replaces_the_default_and_a_role_ladder_replaces_both() {
        let c = config("[ladders]\nlocal-note = [\"x\"]\n");
        assert!(
            !validate(&c, &|_| None).is_empty(),
            "an unknown harness key is a problem"
        );
        let c = config(
            "[ladders]\nclaude = [\"claude-haiku-5-5\", \"claude-sonnet-5-5\"]\npi = [\"inkling-2-mini\", \"opencode:local-qwen-big\"]\n\n[roles.qa]\nladder = [\"claude-sonnet-5-5\", \"claude-opus-5-5\"]\n",
        );
        assert_eq!(validate(&c, &|_| None), Vec::<String>::new());
        let claude = c
            .ladder_for("implement", &AgentPair::new("claude", "claude-haiku-5-5"))
            .unwrap();
        assert_eq!(claude.len(), 2);
        let pi = c
            .ladder_for("implement", &AgentPair::new("pi", "inkling-2-mini"))
            .unwrap();
        assert_eq!(pi[1], AgentPair::new("opencode", "local-qwen-big"));
        let qa = c
            .ladder_for("qa", &AgentPair::new("claude", "claude-sonnet-5-5"))
            .unwrap();
        assert_eq!(qa[1].model, "claude-opus-5-5");
    }

    #[test]
    fn validation_rejects_cycles_misordered_prices_bad_rungs_and_ladders_written_as_fallbacks() {
        let c =
            config("[ladders]\nclaude = [\"claude-haiku\", \"claude-sonnet\", \"claude-haiku\"]\n");
        let problems = validate(&c, &|_| None);
        assert!(problems.iter().any(|p| p.contains("twice")), "{problems:?}");

        let c = config("[ladders]\nclaude = [\"claude-opus\", \"claude-haiku\"]\n");
        let price = |p: &AgentPair| match p.model.as_str() {
            "claude-opus" => Some(15.0),
            "claude-haiku" => Some(1.0),
            _ => None,
        };
        let problems = validate(&c, &price);
        assert!(
            problems.iter().any(|p| p.contains("not ordered by price")),
            "{problems:?}"
        );
        assert!(
            validate(&c, &|_| None).is_empty(),
            "unknown prices are not compared"
        );

        let c = config("[ladders]\nnonsense = [\"a-model\"]\n[roles.x]\nladder = []\n");
        let problems = validate(&c, &|_| None);
        assert!(
            problems.iter().any(|p| p.contains("unknown harness")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("no rungs")),
            "{problems:?}"
        );

        let c = config(
            "[ladders]\nclaude = [\"claude-haiku\", \"claude-sonnet\"]\n\n[[fallbacks]]\nharness = \"claude\"\nmodel = \"claude-haiku\"\nto = { harness = \"claude\", model = \"claude-sonnet\" }\n",
        );
        let problems = validate(&c, &|_| None);
        assert!(
            problems.iter().any(|p| p.contains("fallbacks")),
            "{problems:?}"
        );
        // A fallback that goes down the ladder is the usual use and is fine.
        let c = config(
            "[ladders]\nclaude = [\"claude-haiku\", \"claude-sonnet\"]\n\n[[fallbacks]]\nharness = \"claude\"\nmodel = \"claude-sonnet\"\nto = { harness = \"claude\", model = \"claude-haiku\" }\n",
        );
        assert!(validate(&c, &|_| None).is_empty());

        let c = config("[escalation]\nstart_above = [\"integration\", \"wizard:implement\"]\n");
        assert_eq!(validate(&c, &|_| None).len(), 2);
    }

    #[test]
    fn the_defaults_are_the_owner_s() {
        let d = EscalationConfig::default();
        assert!(d.enabled && !d.allow_cloud_from_local);
        assert_eq!(d.max_promotions_per_ticket, 1);
        assert_eq!(
            d.start_above,
            vec!["integration:implement", "skeleton:implement"]
        );
        let c = config("[escalation]\nmax_promotions_per_ticket = 2\n");
        let e = c.escalation_config();
        assert_eq!(e.max_promotions_per_ticket, 2);
        assert_eq!(e.start_above.len(), 2, "unset keys keep their defaults");
        let none = Availability {
            harness_found: &|_| true,
            listed: &|_| true,
            priced: &|_| true,
            cap_set: false,
        };
        assert!(summary_lines(&c, &none)[0].contains("2 promotion"));
    }

    // --- availability: only rungs that exist and can be used -------------------------------

    fn all_there() -> Availability<'static> {
        Availability {
            harness_found: &|_| true,
            listed: &|_| true,
            priced: &|_| true,
            cap_set: false,
        }
    }

    fn models(rungs: &UsableLadder) -> Vec<&str> {
        rungs.rungs.iter().map(|p| p.model.as_str()).collect()
    }

    #[test]
    fn a_denied_model_is_left_out_so_nothing_promotes_to_it() {
        let mut c = config("");
        c.models.as_mut().unwrap().denied = vec!["claude-opus".to_string()];
        let full = c.default_claude_ladder();
        let usable = usable_ladder(&c, &full, None, false, &all_there());
        assert_eq!(models(&usable), vec!["claude-haiku", "claude-sonnet"]);
        assert_eq!(usable.removed.len(), 1);
        assert!(
            usable.removed[0].1.contains("denied"),
            "{:?}",
            usable.removed
        );
        // From Sonnet there is no usable higher rung: the engine has nowhere to go.
        let mut f = Fixture::haiku_implement();
        f.pos = Position {
            rung: 1,
            ladder_len: usable.rungs.len(),
            current_local: false,
            next_local: false,
            promoted: true,
        };
        f.weakening = Some("a test file was deleted".into());
        assert_eq!(trigger(f.decide(Event::Advanced { summary: "done" })), None);
        // An allowlist that lacks a model does the same.
        let mut c = config("");
        c.models.as_mut().unwrap().allowed = vec!["claude-haiku".into(), "claude-sonnet".into()];
        let usable = usable_ladder(&c, &c.default_claude_ladder(), None, false, &all_there());
        assert_eq!(models(&usable), vec!["claude-haiku", "claude-sonnet"]);
    }

    #[test]
    fn a_model_missing_from_the_known_model_list_is_left_out() {
        let c = config("");
        let avail = Availability {
            listed: &|p| p.model != "claude-opus",
            ..all_there()
        };
        let usable = usable_ladder(&c, &c.default_claude_ladder(), None, false, &avail);
        assert_eq!(models(&usable), vec!["claude-haiku", "claude-sonnet"]);
    }

    #[test]
    fn rungs_of_a_harness_that_is_not_installed_are_skipped_but_the_running_pair_stays() {
        let c =
            config("[ladders]\npi = [\"pi:a-model\", \"opencode:b-model\", \"codex:c-model\"]\n");
        let ladder = c
            .ladder_for("implement", &AgentPair::new("pi", "a-model"))
            .unwrap();
        let avail = Availability {
            harness_found: &|h| h != "opencode",
            ..all_there()
        };
        let usable = usable_ladder(&c, &ladder, None, false, &avail);
        assert_eq!(models(&usable), vec!["a-model", "c-model"]);
        assert!(usable.removed[0].1.contains("not installed"));
        // The pair that is running keeps its place even when it would not pass.
        let keep = AgentPair::new("opencode", "b-model");
        let usable = usable_ladder(&c, &ladder, Some(&keep), false, &avail);
        assert_eq!(models(&usable), vec!["a-model", "b-model", "c-model"]);
    }

    #[test]
    fn a_cloud_rung_after_a_local_one_is_skipped_unless_cloud_is_allowed() {
        let c = config(
            "[ladders]\npi = [\"pi:inkling-2-mini\", \"opencode:local-qwen-big\", \"claude:claude-sonnet\"]\n",
        );
        let ladder = c
            .ladder_for("implement", &AgentPair::new("pi", "inkling-2-mini"))
            .unwrap();
        assert!(c.is_local_pair(&ladder[0]));
        let off = usable_ladder(&c, &ladder, None, false, &all_there());
        assert!(!models(&off).contains(&"claude-sonnet"), "{off:?}");
        assert!(off
            .removed
            .iter()
            .any(|(p, why)| p.model == "claude-sonnet" && why.contains("allow_cloud_from_local")));
        let on = usable_ladder(&c, &ladder, None, true, &all_there());
        assert!(models(&on).contains(&"claude-sonnet"));
    }

    #[test]
    fn with_a_spending_cap_a_cloud_rung_needs_a_price_and_a_local_one_does_not() {
        let c = config("[ladders]\npi = [\"pi:inkling-2-mini\", \"claude:claude-sonnet\"]\n");
        let ladder = c
            .ladder_for("implement", &AgentPair::new("pi", "inkling-2-mini"))
            .unwrap();
        let capped = Availability {
            priced: &|_| false,
            cap_set: true,
            ..all_there()
        };
        let usable = usable_ladder(&c, &ladder, None, true, &capped);
        assert_eq!(models(&usable), vec!["inkling-2-mini"]);
        assert!(usable.removed[0].1.contains("price"));
        let uncapped = Availability {
            priced: &|_| false,
            ..all_there()
        };
        assert_eq!(
            usable_ladder(&c, &ladder, None, true, &uncapped)
                .rungs
                .len(),
            2
        );
    }

    #[test]
    fn a_fallback_target_that_cannot_be_used_is_skipped() {
        let c = config(
            "[[fallbacks]]\nharness = \"claude\"\nmodel = \"claude-haiku\"\nto = { harness = \"opencode\", model = \"gone-model\" }\n\n[[fallbacks]]\nharness = \"opencode\"\nmodel = \"gone-model\"\nto = { harness = \"pi\", model = \"inkling-2-mini\" }\n",
        );
        let agent = crate::agents::ResolvedAgent {
            role: "implement".into(),
            pair: AgentPair::new("claude", "claude-haiku"),
            role_fallback: None,
        };
        let exhausted = |p: &AgentPair| p.harness == "claude";
        let usable = |p: &AgentPair| p.harness != "opencode";
        match crate::agents::choose_agent_checked(&c, &agent, &exhausted, &usable) {
            crate::agents::AgentChoice::Run { pair, fallback } => {
                assert!(fallback);
                assert_eq!(
                    pair,
                    AgentPair::new("pi", "inkling-2-mini"),
                    "the chain goes on past the unusable one"
                );
            }
            other => panic!("{other:?}"),
        }
        // With nothing usable at the end, the ticket waits rather than switching.
        let none = |_: &AgentPair| false;
        assert!(matches!(
            crate::agents::choose_agent_checked(&c, &agent, &exhausted, &none),
            crate::agents::AgentChoice::Wait { .. }
        ));
    }

    #[test]
    fn doctor_shows_the_ladder_as_it_can_be_used_and_what_was_left_out() {
        let mut c = config("");
        c.models.as_mut().unwrap().denied = vec!["claude-opus".to_string()];
        let lines = summary_lines(&c, &all_there()).join("\n");
        assert!(
            lines.contains(
                "Ladder claude: claude / claude-haiku -> claude / claude-sonnet (default)"
            ),
            "{lines}"
        );
        assert!(
            lines.contains("left out: claude / claude-opus (it is in [models].denied)"),
            "{lines}"
        );
        let avail = Availability {
            harness_found: &|h| h != "claude",
            ..all_there()
        };
        let lines = summary_lines(&c, &avail).join("\n");
        assert!(lines.contains("no usable higher rung"), "{lines}");
    }
}
