//! Agents: which harness + model pair runs a dispatch, what replaces it when it runs out of
//! usage, and how a usage limit is recognised, timed and captured.
//!
//! A dispatch resolves its pair from `[roles.<role>]` (else `[harness].active` plus the state's or
//! ticket's model). A pair that hits a usage limit is marked exhausted until a resume time; while
//! it is, the role uses its fallback pair (`[roles.<role>].fallback`, else `[[fallbacks]]`,
//! following chains past pairs that are themselves exhausted) or its work waits.

use crate::config::{
    normalize_harness_name, split_harness_model, AgentPair, FallbackTarget, PrismConfig,
};
use crate::dag::Ticket;
use crate::harness::{
    CliHarnessAdapter, HarnessAdapter, HarnessCommandSpec, HarnessError, HarnessInvocation,
    HarnessKind, HarnessOutput, SessionSupport,
};
use crate::state_machine::{StateDefinition, StateRole};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Relative directory of the usage-limit evidence captures.
pub const LIMIT_CAPTURES_REL_DIR: &str = ".prism/state/limit-captures";

/// `PRISM_EXECUTION_PHASE` of an availability probe.
pub const PHASE_USAGE_PROBE: &str = "usage_probe";

/// `PRISM_EXECUTION_PHASE` of a limit cross-check.
pub const PHASE_LIMIT_CROSS_CHECK: &str = "limit_cross_check";

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Harness registry
// ---------------------------------------------------------------------------------------------

/// A harness adapter handed out by a [`HarnessRegistry`].
pub type SharedAdapter<'a> = Arc<dyn HarnessAdapter + Send + Sync + 'a>;

/// Source of harness adapters for a run that may dispatch to several harnesses.
pub trait HarnessRegistry: Sync {
    /// The adapter for `harness` (`opencode`, `claude`, ...), built on first use.
    fn adapter<'a>(&'a self, harness: &str) -> Result<SharedAdapter<'a>, HarnessError>;

    /// Whether `harness` can be used right now (its adapter builds and, for a real CLI harness,
    /// its binary is installed). Promotion and fallbacks never switch to a harness for which this
    /// is false.
    fn is_available(&self, harness: &str) -> bool {
        self.adapter(harness).is_ok()
    }
}

struct ForwardAdapter<'a, A>(&'a A);

impl<A: HarnessAdapter> HarnessAdapter for ForwardAdapter<'_, A> {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        self.0.build_command(invocation)
    }
    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        self.0.invoke(invocation)
    }
    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        self.0.discover_models()
    }
    fn session_support(&self) -> SessionSupport {
        self.0.session_support()
    }
}

/// A registry that answers every harness name with the one adapter it was given (tests and
/// callers that drive a single harness).
pub struct SingleAdapterRegistry<'a, A>(pub &'a A);

impl<A: HarnessAdapter + Sync> HarnessRegistry for SingleAdapterRegistry<'_, A> {
    fn adapter<'a>(&'a self, _harness: &str) -> Result<SharedAdapter<'a>, HarnessError> {
        Ok(Arc::new(ForwardAdapter(self.0)))
    }
}

/// Builds and caches one [`CliHarnessAdapter`] per harness kind from `prism.config.toml`.
pub struct CliHarnessRegistry {
    config: PrismConfig,
    prism_binary: PathBuf,
    workspace_root: Option<PathBuf>,
    cache: Mutex<HashMap<String, Arc<CliHarnessAdapter>>>,
}

impl CliHarnessRegistry {
    pub fn from_prism_config(config: &PrismConfig, prism_binary: impl Into<PathBuf>) -> Self {
        Self {
            config: config.clone(),
            prism_binary: prism_binary.into(),
            workspace_root: None,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The workspace whose `[permissions]` and plan every dispatch re-reads.
    pub fn with_workspace_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.workspace_root = Some(root.into());
        self
    }

    /// The concrete adapter for `harness`, built on first use and cached.
    pub fn cli_adapter(&self, harness: &str) -> Result<Arc<CliHarnessAdapter>, HarnessError> {
        let name = normalize_harness_name(harness);
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = cache.get(&name) {
            return Ok(existing.clone());
        }
        let built = Arc::new(self.build(&name)?);
        cache.insert(name, built.clone());
        Ok(built)
    }

    fn build(&self, name: &str) -> Result<CliHarnessAdapter, HarnessError> {
        let binary = self.config.harness_binary_path(name);
        let kind = if name == "custom" {
            HarnessKind::Custom(binary.clone().ok_or(HarnessError::MissingCustomBinary)?)
        } else {
            HarnessKind::from_name(name)?
        };
        let models_cfg = self.config.models_config();
        let advisor_model = models_cfg.resolve_advisor_model();
        Ok(
            CliHarnessAdapter::new(kind, binary.map(PathBuf::from), self.prism_binary.clone())
                .with_claude_permission_mode(self.config.harness.claude_permission_mode.clone())
                .with_permissions(&self.config, self.workspace_root.clone())
                .with_claude_lean(
                    self.config.harness.claude_lean,
                    self.config.harness.claude_tools.clone(),
                )
                .with_list_models_command(models_cfg.list_models_command)
                .with_endpoints(models_cfg.endpoints)
                .with_advisor_model(advisor_model)
                .with_claude_max_budget_usd(
                    self.config.runner_config().max_budget_usd_per_dispatch,
                ),
        )
    }
}

impl HarnessRegistry for CliHarnessRegistry {
    fn is_available(&self, harness: &str) -> bool {
        if self.cli_adapter(harness).is_err() {
            return false;
        }
        let name = normalize_harness_name(harness);
        if name == "custom" {
            return true;
        }
        crate::harness_detect::detect_harnesses_for(false, &|h| self.config.harness_binary_path(h))
            .iter()
            .any(|d| d.name == name && d.found)
    }

    fn adapter<'a>(&'a self, harness: &str) -> Result<SharedAdapter<'a>, HarnessError> {
        let adapter: SharedAdapter<'a> = self.cli_adapter(harness)?;
        Ok(adapter)
    }
}

// ---------------------------------------------------------------------------------------------
// Pair resolution
// ---------------------------------------------------------------------------------------------

/// The agent a role resolves to, before availability is considered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAgent {
    /// Role name (`implement`, `qa`, `planner`, a custom name, or `other`).
    pub role: String,
    /// Harness (canonical name) and model (aliases resolved).
    pub pair: AgentPair,
    /// `[roles.<role>].fallback`, when set: it wins over `[[fallbacks]]` for this role.
    pub role_fallback: Option<FallbackTarget>,
}

fn resolve_model(config: &PrismConfig, alias_or_model: &str) -> String {
    let resolved = config.resolve_model_alias(alias_or_model);
    if alias_or_model == "planning" && (resolved == "planning" || resolved.trim().is_empty()) {
        config.resolve_model_alias(&config.planning.default_model)
    } else {
        resolved
    }
}

/// The agent for `role` when no state or ticket is involved (the planner, plan generation, the
/// milestone check): `[roles.<role>]`, else `[harness].active` + `default_model`.
pub fn resolve_role_agent(config: &PrismConfig, role: &str, default_model: &str) -> ResolvedAgent {
    let entry = config.role_config(role);
    let harness = entry
        .and_then(|r| r.harness.as_deref())
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .unwrap_or(config.harness.active.as_str());
    let model = entry
        .and_then(|r| r.model.as_deref())
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| resolve_model(config, m))
        .unwrap_or_else(|| default_model.to_string());
    ResolvedAgent {
        role: role.to_string(),
        pair: AgentPair::new(normalize_harness_name(harness), model),
        role_fallback: entry.and_then(|r| r.fallback.clone()),
    }
}

/// Role of the high-stakes reviewer (`[roles.high_stakes_review]`): QA of integration and skeleton
/// slices, and every milestone check, when the role is configured.
pub const HIGH_STAKES_ROLE: &str = "high_stakes_review";

/// The `high_stakes_review` agent, when `[roles.high_stakes_review]` is configured. Unset parts of
/// the entry (harness, model) fall back to what the reviewing step would use without the role:
/// `[harness].active` and `default_model`. A model pinned on the state itself (`pinned_model`)
/// wins over the role's model.
pub fn resolve_high_stakes_agent(
    config: &PrismConfig,
    default_model: &str,
    pinned_model: Option<&str>,
) -> Option<ResolvedAgent> {
    config.role_config(HIGH_STAKES_ROLE)?;
    let mut agent = resolve_role_agent(config, HIGH_STAKES_ROLE, default_model);
    if let Some(pin) = pinned_model.map(str::trim).filter(|m| !m.is_empty()) {
        agent.pair.model = resolve_model(config, pin);
    }
    Some(agent)
}

/// The agent that runs `state` for `ticket`.
///
/// Order: the `[roles]` entry of the state's role; else `[harness].active` with the state's
/// `model`, else the ticket's model. A model the USER assigned to the ticket (the assignee picker
/// / `prism ticket assign`) overrides the model of the implement-type (rework target) state, and
/// may be written `harness:model` to choose the harness too.
pub fn resolve_state_agent(
    config: &PrismConfig,
    state: &StateDefinition,
    ticket: &Ticket,
) -> ResolvedAgent {
    let mut role = state.role_key();
    let skeleton = ticket.kind == crate::dag::TicketKind::Skeleton;
    // A skeleton slice runs its implement step as the `skeleton` role when one is configured
    // (typically the strongest model: everything else builds on it).
    if skeleton && state.has_role(StateRole::Implement) && config.role_config("skeleton").is_some()
    {
        role = "skeleton".to_string();
    // An integration slice runs its implement step as the `integrate` role when one is
    // configured; the `integrate` role itself falls back to the implement agent.
    } else if state.has_role(StateRole::Implement)
        && ticket.kind == crate::dag::TicketKind::Integration
        && config.role_config(StateRole::Integrate.as_str()).is_some()
    {
        role = StateRole::Integrate.as_str().to_string();
    } else if state.has_role(StateRole::Integrate)
        && config.role_config(StateRole::Integrate.as_str()).is_none()
    {
        role = StateRole::Implement.as_str().to_string();
    }
    let (ticket_harness, ticket_model_raw) = split_harness_model(&ticket.model_assignment.model);
    let ticket_model = config.resolve_model_alias(ticket_model_raw);
    let default_model = state
        .model
        .as_deref()
        .map(|m| resolve_model(config, m))
        .unwrap_or_else(|| ticket_model.clone());
    // The review of an integration or skeleton slice (where components meet the app) runs as the
    // high-stakes reviewer when that role is configured; without it nothing changes.
    if state.has_role(StateRole::Qa)
        && matches!(
            ticket.kind,
            crate::dag::TicketKind::Integration | crate::dag::TicketKind::Skeleton
        )
    {
        if let Some(agent) =
            resolve_high_stakes_agent(config, &default_model, state.model.as_deref())
        {
            return agent;
        }
    }
    // A domain expert (`expert = "sv.rtl_author"`) runs as its own `[roles]` entry when there is
    // one; without it the base role above applies, exactly as if no expert were named.
    if let Some(expert) = state
        .expert
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty() && config.role_config(e).is_some())
    {
        role = expert.to_string();
    }
    let mut agent = resolve_role_agent(config, &role, &default_model);
    // A skeleton slice never runs on a fallback agent (a weaker model would lay the wrong
    // foundation): it waits for its own agent unless its role names a fallback explicitly.
    if skeleton && agent.role_fallback.is_none() {
        agent.role_fallback = Some(FallbackTarget::None);
    }
    if state.is_rework_target() {
        if ticket.model_assignment.user_override && !ticket_model.trim().is_empty() {
            agent.pair.model = ticket_model;
        }
        // A harness prefix is only ever written by the user, so it is honoured whenever present.
        if let Some(harness) = ticket_harness {
            agent.pair.harness = harness;
        }
    }
    agent
}

/// What a dispatch does given which pairs are exhausted right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentChoice {
    /// Dispatch to `pair`; `fallback` is true when it is not the role's main pair.
    Run { pair: AgentPair, fallback: bool },
    /// Nothing usable: wait for `waiting_on` (the role's main pair) to come back.
    Wait { waiting_on: AgentPair },
}

/// Pick the pair to dispatch to: the main pair unless it is exhausted, else its fallback,
/// following `[[fallbacks]]` chains past pairs that are themselves exhausted. A role-level
/// `fallback` wins over the table for the first hop; `"none"` at either level, or no entry at
/// all, means wait.
pub fn choose_agent(
    config: &PrismConfig,
    agent: &ResolvedAgent,
    is_exhausted: &dyn Fn(&AgentPair) -> bool,
) -> AgentChoice {
    choose_agent_checked(config, agent, is_exhausted, &|_| true)
}

/// [`choose_agent`] that also never switches to a fallback that cannot be used (`is_usable`: its
/// model is allowed and listed and its harness installed). Such a target is skipped as quietly
/// as one that is out of usage; the role's own pair is always tried first as it is.
pub fn choose_agent_checked(
    config: &PrismConfig,
    agent: &ResolvedAgent,
    is_exhausted: &dyn Fn(&AgentPair) -> bool,
    is_usable: &dyn Fn(&AgentPair) -> bool,
) -> AgentChoice {
    let main = config.canonical_pair(&agent.pair);
    if !is_exhausted(&main) {
        return AgentChoice::Run {
            pair: main,
            fallback: false,
        };
    }
    let wait = AgentChoice::Wait {
        waiting_on: main.clone(),
    };
    let mut visited = vec![main.clone()];
    let mut next: Option<FallbackTarget> = agent
        .role_fallback
        .clone()
        .or_else(|| config.fallback_rule_for(&main).cloned());
    loop {
        let candidate = match next {
            Some(FallbackTarget::Pair(pair)) => config.canonical_pair(&pair),
            Some(FallbackTarget::None) | None => return wait,
        };
        // Validation rejects cycles; a config that was never validated must still not spin.
        if visited.contains(&candidate) {
            return wait;
        }
        if !is_exhausted(&candidate) && is_usable(&candidate) {
            return AgentChoice::Run {
                pair: candidate,
                fallback: true,
            };
        }
        next = config.fallback_rule_for(&candidate).cloned();
        visited.push(candidate);
    }
}

// ---------------------------------------------------------------------------------------------
// Usage limits
// ---------------------------------------------------------------------------------------------

/// A harness output that says the account is out of usage (quota, rate limit, session limit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageLimit {
    /// The line that says so.
    pub reason: String,
    /// When the harness says the allowance comes back, if it says.
    pub resume_at_epoch_secs: Option<u64>,
}

const USAGE_LIMIT_MARKERS: &[&str] = &[
    "usage limit",
    "quota",
    "rate limit",
    "rate_limit",
    "ratelimit",
    "429",
    "too many requests",
    "resource_exhausted",
    "resource exhausted",
    "out of credits",
    "credit balance is too low",
];

/// Wording that is a usage limit beyond doubt, e.g. Claude Code's
/// "You've hit your 5-hour limit · resets 6:50am (America/Chicago)".
fn line_is_explicit_limit(lower: &str) -> bool {
    lower.contains("usage limit")
        || (lower.contains("limit") && (lower.contains("hit your") || lower.contains("resets")))
        || (lower.contains("quota") && lower.contains("resets"))
}

fn line_is_usage_limit(lower: &str) -> bool {
    USAGE_LIMIT_MARKERS.iter().any(|m| lower.contains(m)) || line_is_explicit_limit(lower)
}

/// Recognise a usage limit anywhere in `text` (stdout, stderr or a JSON envelope) and parse the
/// resume time when one is given.
pub fn detect_usage_limit(text: &str, now_epoch_secs: u64) -> Option<UsageLimit> {
    detect_limit_with(text, now_epoch_secs, line_is_usage_limit)
}

/// Like [`detect_usage_limit`] but only for unmistakable wording: used on the text of an agent
/// that exited 0 without a signal, where a loose marker such as "rate limit" may simply be what
/// the agent was writing about.
pub fn detect_explicit_usage_limit(text: &str, now_epoch_secs: u64) -> Option<UsageLimit> {
    detect_limit_with(text, now_epoch_secs, line_is_explicit_limit)
}

fn detect_limit_with(
    text: &str,
    now_epoch_secs: u64,
    is_limit: fn(&str) -> bool,
) -> Option<UsageLimit> {
    let line = text
        .lines()
        .find(|line| is_limit(&line.to_ascii_lowercase()))?;
    let reason: String = line.trim().chars().take(400).collect();
    let resume_at_epoch_secs =
        parse_resume_time(line, now_epoch_secs).or_else(|| parse_resume_time(text, now_epoch_secs));
    Some(UsageLimit {
        reason,
        resume_at_epoch_secs,
    })
}

/// Raw exit code, stdout and stderr a harness error carries (what the evidence capture stores).
pub fn error_raw_output(err: &HarnessError) -> (Option<i32>, String, String) {
    match err {
        HarnessError::NonZeroExit {
            exit_code,
            stdout,
            stderr,
            ..
        } => (*exit_code, stdout.clone(), stderr.clone()),
        HarnessError::MissingSignal { stdout } => (Some(0), stdout.clone(), String::new()),
        other => (None, String::new(), other.to_string()),
    }
}

/// The usage limit a failed dispatch reports, if that is why it failed.
pub fn usage_limit_from_error(err: &HarnessError, now_epoch_secs: u64) -> Option<UsageLimit> {
    match err {
        HarnessError::NonZeroExit { stdout, stderr, .. } => {
            detect_usage_limit(stderr, now_epoch_secs)
                .or_else(|| detect_usage_limit(stdout, now_epoch_secs))
        }
        // Exit 0 with the limit message instead of a signal (headless Claude Code).
        HarnessError::MissingSignal { stdout } => {
            detect_explicit_usage_limit(stdout, now_epoch_secs)
        }
        _ => None,
    }
}

fn find_ci(haystack_lower: &str, needle: &str, from: usize) -> Option<usize> {
    haystack_lower
        .get(from..)
        .and_then(|rest| rest.find(needle))
        .map(|pos| pos + from)
}

/// Parse a duration such as `79h51m36s`, `1h 30m`, `45 seconds`, `2 hours` or a bare number of
/// seconds at the start of `text`.
pub fn parse_duration_secs(text: &str) -> Option<u64> {
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    let mut total: u64 = 0;
    let mut parts = 0usize;
    loop {
        while i < bytes.len() && (bytes[i] == ' ' || bytes[i] == ',') {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if start == i {
            break;
        }
        let number: u64 = bytes[start..i].iter().collect::<String>().parse().ok()?;
        while i < bytes.len() && bytes[i] == ' ' {
            i += 1;
        }
        let unit_start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        let unit: String = bytes[unit_start..i]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        let factor = match unit.as_str() {
            "d" | "day" | "days" => 86_400,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600,
            "m" | "min" | "mins" | "minute" | "minutes" => 60,
            "s" | "sec" | "secs" | "second" | "seconds" => 1,
            "" if parts == 0 => {
                // A bare number: seconds (`Retry-After: 30`).
                return Some(number);
            }
            _ => {
                // Not a duration unit: stop before this number.
                break;
            }
        };
        total = total.saturating_add(number.saturating_mul(factor));
        parts += 1;
    }
    (parts > 0).then_some(total)
}

/// A wall-clock reset time: hour (0-23), minute and an optional IANA time zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockTime {
    pub hour: u32,
    pub minute: u32,
    pub time_zone: Option<String>,
}

/// Parse `6:50am (America/Chicago)`, `3pm`, `18:05` at the start of `text`.
pub fn parse_clock_time(text: &str) -> Option<ClockTime> {
    let chars: Vec<char> = text.trim_start().chars().collect();
    let mut i = 0usize;
    let digits = |i: &mut usize| -> Option<u32> {
        let start = *i;
        while *i < chars.len() && chars[*i].is_ascii_digit() && *i - start < 2 {
            *i += 1;
        }
        (start != *i)
            .then(|| chars[start..*i].iter().collect::<String>().parse().ok())
            .flatten()
    };
    let mut hour = digits(&mut i)?;
    let mut minute = 0u32;
    let mut has_colon = false;
    if i < chars.len() && chars[i] == ':' {
        i += 1;
        minute = digits(&mut i)?;
        has_colon = true;
    }
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    let suffix: String = chars[i..]
        .iter()
        .take(2)
        .collect::<String>()
        .to_ascii_lowercase();
    let meridiem = match suffix.as_str() {
        "am" => Some(false),
        "pm" => Some(true),
        _ => None,
    };
    if let Some(pm) = meridiem {
        i += 2;
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = match (pm, hour) {
            (false, 12) => 0,
            (true, 12) => 12,
            (true, h) => h + 12,
            (false, h) => h,
        };
    } else if !has_colon {
        // A bare number is not a clock time.
        return None;
    }
    if hour > 23 || minute > 59 {
        return None;
    }
    // Optional "(Area/City)".
    let rest: String = chars[i..].iter().collect();
    let rest = rest.trim_start();
    let time_zone = rest
        .strip_prefix('(')
        .and_then(|r| r.split_once(')'))
        .map(|(tz, _)| tz.trim().to_string())
        .filter(|tz| {
            !tz.is_empty()
                && tz.len() <= 64
                && tz
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
        });
    Some(ClockTime {
        hour,
        minute,
        time_zone,
    })
}

/// Seconds since local midnight right now, in `time_zone` (the system zone when `None`),
/// read in-process with `jiff` (system zone database, bundled one on Windows); `None` when the
/// zone is unknown.
pub fn local_seconds_of_day(time_zone: Option<&str>) -> Option<u32> {
    let now = jiff::Timestamp::now();
    let zoned = match time_zone {
        Some(tz) => now.in_tz(tz).ok()?,
        None => now.to_zoned_datetime(jiff::tz::TimeZone::system()),
    };
    let t = zoned.time();
    Some(t.hour() as u32 * 3600 + t.minute() as u32 * 60 + t.second() as u32)
}

/// The next time the clock shows `target_secs_of_day`, given that it shows `now_secs_of_day` at
/// `now_epoch_secs`.
pub fn next_occurrence(now_epoch_secs: u64, now_secs_of_day: u32, target_secs_of_day: u32) -> u64 {
    let delta = (target_secs_of_day as i64 - now_secs_of_day as i64).rem_euclid(86_400);
    now_epoch_secs + if delta == 0 { 86_400 } else { delta as u64 }
}

/// When a clock time next occurs, as epoch seconds.
pub fn resolve_clock_time(clock: &ClockTime, now_epoch_secs: u64) -> Option<u64> {
    let now_of_day = local_seconds_of_day(clock.time_zone.as_deref())?;
    // The clock was read a moment after `now_epoch_secs`: a few seconds late is harmless, a
    // second early would probe just before the reset.
    Some(
        next_occurrence(
            now_epoch_secs,
            now_of_day,
            clock.hour * 3600 + clock.minute * 60,
        ) + 5,
    )
}

/// Parse the resume time out of a usage-limit message: a duration (`Resets in 79h51m36s`,
/// `retry after 30 seconds`) or a clock time (`resets 6:50am (America/Chicago)`), else `None`.
pub fn parse_resume_time(text: &str, now_epoch_secs: u64) -> Option<u64> {
    let lower = text.to_ascii_lowercase();
    for keyword in [
        "resets in ",
        "reset in ",
        "retry after ",
        "retry-after: ",
        "retry-after ",
        "retry in ",
        "try again in ",
        "available again in ",
    ] {
        let mut from = 0usize;
        while let Some(pos) = find_ci(&lower, keyword, from) {
            let start = pos + keyword.len();
            if let Some(secs) = text.get(start..).and_then(parse_duration_secs) {
                return Some(now_epoch_secs.saturating_add(secs));
            }
            from = start;
        }
    }
    for keyword in ["resets at ", "reset at ", "resets ", "try again at "] {
        let mut from = 0usize;
        while let Some(pos) = find_ci(&lower, keyword, from) {
            let start = pos + keyword.len();
            if let Some(clock) = text.get(start..).and_then(parse_clock_time) {
                return resolve_clock_time(&clock, now_epoch_secs);
            }
            from = start;
        }
    }
    None
}

/// Seconds until the next probe of a pair whose resume time is unknown: one entry of
/// `[runner].usage_probe_secs` per probe already made, the last value repeating.
pub fn probe_delay_secs(schedule: &[u64], probes_done: u32) -> u64 {
    match schedule {
        [] => crate::config::DEFAULT_USAGE_PROBE_SECS[0],
        _ => schedule[(probes_done as usize).min(schedule.len() - 1)],
    }
}

// ---------------------------------------------------------------------------------------------
// Probes and evidence capture
// ---------------------------------------------------------------------------------------------

/// Raw result of a one-line prompt sent through a pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeResult {
    pub harness: String,
    pub model: String,
    /// `"succeeded"` (the harness answered), `"limited"` (it reported a usage limit) or
    /// `"failed"` (it could not be run or failed for another reason).
    pub outcome: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// Resume time parsed from a `"limited"` answer.
    #[serde(default)]
    pub resume_at_epoch_secs: Option<u64>,
    /// What the call used (role `probe` in the usage totals): reported by the harness, else an
    /// estimate from the text lengths. `None` when the harness could not be run at all.
    #[serde(default)]
    pub usage: Option<crate::harness::TokenUsage>,
}

impl ProbeResult {
    pub fn succeeded(&self) -> bool {
        self.outcome == "succeeded"
    }
    pub fn limited(&self) -> bool {
        self.outcome == "limited"
    }
}

/// Send the one-line probe prompt through `pair` and report what came back. A harness that
/// answers at all (even without an AgentSignal, which a one-line prompt never asks for) counts as
/// available.
pub fn probe_pair(
    registry: &dyn HarnessRegistry,
    workspace_root: &Path,
    pair: &AgentPair,
    phase: &str,
) -> ProbeResult {
    // The one-line prompt is the workspace's own file, like every other prompt.
    let prompt = crate::prompts::render(
        workspace_root,
        if phase == PHASE_LIMIT_CROSS_CHECK {
            "probe/cross-check"
        } else {
            "probe/usage-probe"
        },
        &crate::prompts::Data::new()
            .set("harness", pair.harness.clone())
            .set("model", pair.model.clone()),
    )
    .trim()
    .to_string();
    let estimate = |stdout: &str| Some(crate::harness::TokenUsage::estimate(&prompt, stdout));
    let base = |outcome: &str, exit_code, stdout: String, stderr: String, resume| ProbeResult {
        harness: pair.harness.clone(),
        model: pair.model.clone(),
        outcome: outcome.to_string(),
        exit_code,
        usage: exit_code.and_then(|_| estimate(&stdout)),
        stdout,
        stderr,
        resume_at_epoch_secs: resume,
    };
    let working_dir = workspace_root.join(".prism/state/usage-probe");
    if let Err(err) = std::fs::create_dir_all(&working_dir) {
        return base("failed", None, String::new(), err.to_string(), None);
    }
    let adapter = match registry.adapter(&pair.harness) {
        Ok(adapter) => adapter,
        Err(err) => return base("failed", None, String::new(), err.to_string(), None),
    };
    let invocation = HarnessInvocation {
        working_dir,
        prompt: prompt.clone(),
        model: Some(pair.model.clone()),
        skill_file: None,
        env: vec![
            ("PRISM_EXECUTION_PHASE".into(), phase.to_string()),
            ("PRISM_STATE_ID".into(), phase.to_string()),
            ("PRISM_MODEL".into(), pair.model.clone()),
            (
                "PRISM_WORKSPACE_ROOT".into(),
                workspace_root.display().to_string(),
            ),
        ],
        resume_session: None,
    };
    let now = now_epoch_secs();
    match adapter.invoke(&invocation) {
        Ok(out) => {
            let reported = out.usage.clone().map(|u| crate::harness::TokenUsage {
                dispatches: 1,
                estimated: false,
                ..u
            });
            let mut result = base("succeeded", out.exit_code, out.stdout, out.stderr, None);
            if reported.is_some() {
                result.usage = reported;
            }
            result
        }
        Err(err) => {
            let (exit_code, stdout, stderr) = error_raw_output(&err);
            match usage_limit_from_error(&err, now) {
                Some(limit) => base(
                    "limited",
                    exit_code,
                    stdout,
                    stderr,
                    limit.resume_at_epoch_secs,
                ),
                // Answered without a signal: the probe never asks for one.
                None if matches!(
                    err,
                    HarnessError::MissingSignal { .. } | HarnessError::InvalidSignal { .. }
                ) =>
                {
                    base("succeeded", exit_code, stdout, stderr, None)
                }
                None => base("failed", exit_code, stdout, stderr, None),
            }
        }
    }
}

/// Evidence written the moment a dispatch is classified as a usage limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitCapture {
    pub timestamp_epoch_secs: u64,
    pub harness: String,
    pub model: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// The line PRISM classified as the limit.
    pub reason: String,
    #[serde(default)]
    pub resume_at_epoch_secs: Option<u64>,
    /// The `[runner].limit_cross_check` probe, when configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_check: Option<ProbeResult>,
    /// `"separate"` (the cross-check pair still answered), `"shared"` (it hit a limit too) or
    /// `"unknown"` (it failed for another reason). Absent without a cross-check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_check_allowance: Option<String>,
}

fn file_slug(text: &str) -> String {
    let slug: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if slug.is_empty() {
        "harness".to_string()
    } else {
        slug
    }
}

/// Write `capture` to `.prism/state/limit-captures/<epoch>-<harness>.json` (a numeric suffix keeps
/// two captures of the same second apart), and the cross-check's raw output next to it. Never
/// fails the caller: an error is reported on stderr and `None` returned.
pub fn write_limit_capture(workspace_root: &Path, capture: &LimitCapture) -> Option<PathBuf> {
    let dir = workspace_root.join(LIMIT_CAPTURES_REL_DIR);
    let result = (|| -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(&dir)?;
        let stem = format!(
            "{}-{}",
            capture.timestamp_epoch_secs,
            file_slug(&capture.harness)
        );
        let mut path = dir.join(format!("{stem}.json"));
        let mut n = 1u32;
        while path.exists() {
            n += 1;
            path = dir.join(format!("{stem}-{n}.json"));
        }
        let body = serde_json::to_string_pretty(capture).map_err(std::io::Error::other)?;
        crate::fs_util::atomic_write(&path, format!("{body}\n").as_bytes())?;
        if let Some(cross) = &capture.cross_check {
            let raw = path.with_extension("cross-check.json");
            let body = serde_json::to_string_pretty(cross).map_err(std::io::Error::other)?;
            crate::fs_util::atomic_write(&raw, format!("{body}\n").as_bytes())?;
        }
        Ok(path)
    })();
    match result {
        Ok(path) => Some(path),
        Err(err) => {
            eprintln!("prism: could not write the usage-limit capture: {err}");
            None
        }
    }
}

/// What [`capture_usage_limit`] did.
#[derive(Debug, Clone, Default)]
pub struct CaptureOutcome {
    /// The capture file, when it could be written.
    pub path: Option<PathBuf>,
    /// The cross-check probe, when one ran (its usage belongs in the totals under role `probe`).
    pub cross_check: Option<ProbeResult>,
}

/// Capture a usage limit: write the raw evidence and, when `[runner].limit_cross_check` is set
/// (and is not the limited pair itself), send one tiny prompt through that pair and record
/// whether it has a separate or a shared allowance. Works unattended and never fails.
#[allow(clippy::too_many_arguments)]
pub fn capture_usage_limit(
    workspace_root: &Path,
    config: &PrismConfig,
    registry: &dyn HarnessRegistry,
    pair: &AgentPair,
    role: Option<&str>,
    subject: Option<&str>,
    err: &HarnessError,
    limit: &UsageLimit,
) -> CaptureOutcome {
    let (exit_code, stdout, stderr) = error_raw_output(err);
    let mut capture = LimitCapture {
        timestamp_epoch_secs: now_epoch_secs(),
        harness: pair.harness.clone(),
        model: pair.model.clone(),
        role: role.map(str::to_string),
        subject: subject.map(str::to_string),
        exit_code,
        stdout,
        stderr,
        reason: limit.reason.clone(),
        resume_at_epoch_secs: limit.resume_at_epoch_secs,
        cross_check: None,
        cross_check_allowance: None,
    };
    if let Some(cross_pair) = config
        .runner_config()
        .limit_cross_check
        .map(|p| config.canonical_pair(&p))
        .filter(|p| p != &config.canonical_pair(pair))
    {
        let probe = probe_pair(
            registry,
            workspace_root,
            &cross_pair,
            PHASE_LIMIT_CROSS_CHECK,
        );
        capture.cross_check_allowance = Some(
            match probe.outcome.as_str() {
                "succeeded" => "separate",
                "limited" => "shared",
                _ => "unknown",
            }
            .to_string(),
        );
        capture.cross_check = Some(probe);
    }
    let path = write_limit_capture(workspace_root, &capture);
    CaptureOutcome {
        path,
        cross_check: capture.cross_check,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integration_slices_use_the_implement_agent_unless_an_integrate_role_exists() {
        use crate::dag::{TicketDag, TicketKind};
        let mut config = crate::plan_gen::default_starter_config();
        let implement = StateDefinition::agent("build", "Build", "a.md");
        let mut implement = implement;
        implement.role = Some(StateRole::Implement);
        let mut integrate = StateDefinition::agent("wire", "Wire", "a.md");
        integrate.role = Some(StateRole::Integrate);
        let dag: TicketDag = serde_json::from_value(serde_json::json!({
            "project_id": "p", "project_name": "P", "architectural_layers": ["Core"],
            "output_layers": ["Core"],
            "tickets": [{"id": "T1", "title": "t", "description": "d", "status": "queued",
                "layers_impacted": ["Core"], "implementation_state": "build",
                "model_assignment": {"model": "m", "rationale": ""}, "kind": "integration"}],
        }))
        .unwrap();
        let ticket = &dag.tickets[0];
        assert_eq!(ticket.kind, TicketKind::Integration);
        // No `[roles.integrate]`: both states run as the implement role.
        assert_eq!(
            resolve_state_agent(&config, &implement, ticket).role,
            "implement"
        );
        assert_eq!(
            resolve_state_agent(&config, &integrate, ticket).role,
            "implement"
        );
        config.roles.insert(
            "integrate".into(),
            crate::config::RoleConfig {
                model: Some("wiring-model".into()),
                ..Default::default()
            },
        );
        let agent = resolve_state_agent(&config, &implement, ticket);
        assert_eq!(
            (agent.role.as_str(), agent.pair.model.as_str()),
            ("integrate", "wiring-model")
        );
        let mut component = ticket.clone();
        component.kind = TicketKind::Component;
        assert_eq!(
            resolve_state_agent(&config, &implement, &component).role,
            "implement"
        );
    }

    #[test]
    fn high_stakes_review_covers_integration_and_skeleton_qa_only_when_the_role_is_set() {
        use crate::dag::{TicketDag, TicketKind};
        let mut config = crate::plan_gen::default_starter_config();
        let mut qa = StateDefinition::agent("check", "Check", "a.md");
        qa.role = Some(StateRole::Qa);
        let dag: TicketDag = serde_json::from_value(serde_json::json!({
            "project_id": "p", "project_name": "P", "architectural_layers": ["Core"],
            "output_layers": ["Core"],
            "tickets": [{"id": "T1", "title": "t", "description": "d", "status": "queued",
                "layers_impacted": ["Core"], "implementation_state": "check",
                "model_assignment": {"model": "m", "rationale": ""}, "kind": "integration"}],
        }))
        .unwrap();
        let mut ticket = dag.tickets[0].clone();
        // Unset: the QA agent, as before.
        assert_eq!(resolve_state_agent(&config, &qa, &ticket).role, "qa");
        config.roles.insert(
            HIGH_STAKES_ROLE.into(),
            crate::config::RoleConfig {
                harness: Some("codex".into()),
                model: Some("big".into()),
                fallback: Some(FallbackTarget::None),
                ladder: None,
            },
        );
        let agent = resolve_state_agent(&config, &qa, &ticket);
        assert_eq!(agent.role, HIGH_STAKES_ROLE);
        assert_eq!(
            (agent.pair.harness.as_str(), agent.pair.model.as_str()),
            ("codex", "big")
        );
        assert_eq!(agent.role_fallback, Some(FallbackTarget::None));
        // Skeleton too; components and verticals keep the QA agent.
        ticket.kind = TicketKind::Skeleton;
        assert_eq!(
            resolve_state_agent(&config, &qa, &ticket).role,
            HIGH_STAKES_ROLE
        );
        ticket.kind = TicketKind::Component;
        assert_eq!(resolve_state_agent(&config, &qa, &ticket).role, "qa");
        // Only the review step is affected, and a model pinned on the state wins.
        ticket.kind = TicketKind::Integration;
        let mut implement = StateDefinition::agent("build", "Build", "a.md");
        implement.role = Some(StateRole::Implement);
        assert_eq!(
            resolve_state_agent(&config, &implement, &ticket).role,
            "implement"
        );
        qa.model = Some("pinned".into());
        let pinned = resolve_state_agent(&config, &qa, &ticket);
        assert_eq!(
            (pinned.pair.harness.as_str(), pinned.pair.model.as_str()),
            ("codex", "pinned")
        );
        // A role entry with neither harness nor model uses what the QA step would.
        config
            .roles
            .insert(HIGH_STAKES_ROLE.into(), Default::default());
        qa.model = None;
        let bare = resolve_state_agent(&config, &qa, &ticket);
        assert_eq!(bare.role, HIGH_STAKES_ROLE);
        assert_eq!(bare.pair.harness, config.harness.active);
    }

    #[test]
    fn skeleton_slices_use_the_skeleton_role_and_never_a_fallback_unless_it_names_one() {
        use crate::dag::{TicketDag, TicketKind};
        let mut config = crate::plan_gen::default_starter_config();
        let mut implement = StateDefinition::agent("build", "Build", "a.md");
        implement.role = Some(StateRole::Implement);
        let dag: TicketDag = serde_json::from_value(serde_json::json!({
            "project_id": "p", "project_name": "P", "architectural_layers": ["Core"],
            "output_layers": ["Core"],
            "tickets": [{"id": "T1", "title": "t", "description": "d", "status": "queued",
                "layers_impacted": ["Core"], "implementation_state": "build",
                "model_assignment": {"model": "m", "rationale": ""}, "kind": "skeleton"}],
        }))
        .unwrap();
        let ticket = &dag.tickets[0];
        assert_eq!(ticket.kind, TicketKind::Skeleton);
        // No `[roles.skeleton]`: the implement agent, but never a fallback.
        let agent = resolve_state_agent(&config, &implement, ticket);
        assert_eq!(agent.role, "implement");
        assert_eq!(agent.role_fallback, Some(FallbackTarget::None));
        // With the role: its model, and still no fallback.
        config.roles.insert(
            "skeleton".into(),
            crate::config::RoleConfig {
                model: Some("strong-model".into()),
                ..Default::default()
            },
        );
        let agent = resolve_state_agent(&config, &implement, ticket);
        assert_eq!(
            (agent.role.as_str(), agent.pair.model.as_str()),
            ("skeleton", "strong-model")
        );
        assert_eq!(agent.role_fallback, Some(FallbackTarget::None));
        // An explicit fallback on the role is honoured.
        config.roles.get_mut("skeleton").unwrap().fallback =
            Some(FallbackTarget::Pair(AgentPair::new("claude", "other")));
        let agent = resolve_state_agent(&config, &implement, ticket);
        assert!(matches!(agent.role_fallback, Some(FallbackTarget::Pair(_))));
        // Other kinds are unaffected.
        let mut vertical = ticket.clone();
        vertical.kind = TicketKind::Vertical;
        assert_eq!(
            resolve_state_agent(&config, &implement, &vertical).role,
            "implement"
        );
    }

    fn ticket_of_kind(kind: &str) -> crate::dag::Ticket {
        let dag: crate::dag::TicketDag = serde_json::from_value(serde_json::json!({
            "project_id": "p", "project_name": "P", "architectural_layers": ["Core"],
            "output_layers": ["Core"],
            "tickets": [{"id": "T1", "title": "t", "description": "d", "status": "queued",
                "layers_impacted": ["Core"], "implementation_state": "build",
                "model_assignment": {"model": "m", "rationale": ""}, "kind": kind}],
        }))
        .unwrap();
        dag.tickets[0].clone()
    }

    fn state_with(role: StateRole, expert: Option<&str>) -> StateDefinition {
        let mut s = StateDefinition::agent("build", "Build", "a.md");
        s.role = Some(role);
        s.expert = expert.map(str::to_string);
        s
    }

    fn role_entry(model: &str) -> crate::config::RoleConfig {
        crate::config::RoleConfig {
            model: Some(model.into()),
            ..Default::default()
        }
    }

    #[test]
    fn an_expert_runs_as_its_own_role_entry_else_as_the_base_role() {
        let mut config = crate::plan_gen::default_starter_config();
        let ticket = ticket_of_kind("vertical");
        let state = state_with(StateRole::Implement, Some("sv.rtl_author"));
        // No entry: the base role, as if no expert were named.
        let base = resolve_state_agent(&config, &state, &ticket);
        assert_eq!(base.role, "implement");
        assert_eq!(
            base,
            resolve_state_agent(&config, &state_with(StateRole::Implement, None), &ticket)
        );
        config
            .roles
            .insert("sv.rtl_author".into(), role_entry("expert-model"));
        let agent = resolve_state_agent(&config, &state, &ticket);
        assert_eq!(
            (agent.role.as_str(), agent.pair.model.as_str()),
            ("sv.rtl_author", "expert-model")
        );
        // The base role's own entry is the next fallback.
        let mut config = crate::plan_gen::default_starter_config();
        config
            .roles
            .insert("implement".into(), role_entry("base-model"));
        assert_eq!(
            resolve_state_agent(&config, &state, &ticket).pair.model,
            "base-model"
        );
    }

    #[test]
    fn the_special_cases_still_work_with_an_expert_named() {
        let mut config = crate::plan_gen::default_starter_config();
        // Skeleton: the skeleton role, and never a fallback.
        let skeleton = ticket_of_kind("skeleton");
        let state = state_with(StateRole::Implement, Some("sv.rtl_author"));
        config.roles.insert("skeleton".into(), role_entry("strong"));
        let agent = resolve_state_agent(&config, &state, &skeleton);
        assert_eq!(
            (agent.role.as_str(), agent.pair.model.as_str()),
            ("skeleton", "strong")
        );
        assert_eq!(agent.role_fallback, Some(FallbackTarget::None));
        // Integration: the integrate role; an integrate state without one runs as implement.
        let integration = ticket_of_kind("integration");
        config
            .roles
            .insert("integrate".into(), role_entry("wiring"));
        assert_eq!(
            resolve_state_agent(&config, &state, &integration).role,
            "integrate"
        );
        let mut plain = crate::plan_gen::default_starter_config();
        let integrate = state_with(StateRole::Integrate, Some("sv.rtl_author"));
        assert_eq!(
            resolve_state_agent(&plain, &integrate, &integration).role,
            "implement"
        );
        // High-stakes reviewer: the QA state of an integration slice, expert or not.
        let qa = state_with(StateRole::Qa, Some("sv.reviewer"));
        plain
            .roles
            .insert(HIGH_STAKES_ROLE.into(), role_entry("careful"));
        plain
            .roles
            .insert("sv.reviewer".into(), role_entry("other"));
        let agent = resolve_state_agent(&plain, &qa, &integration);
        assert_eq!(
            (agent.role.as_str(), agent.pair.model.as_str()),
            (HIGH_STAKES_ROLE, "careful")
        );
        // On an ordinary slice the QA expert applies.
        let vertical = ticket_of_kind("vertical");
        assert_eq!(
            resolve_state_agent(&plain, &qa, &vertical).role,
            "sv.reviewer"
        );
        // Rework target: a model the user assigned, and a `harness:` prefix, still win.
        let mut assigned = ticket_of_kind("vertical");
        assigned.model_assignment.user_override = true;
        assigned.model_assignment.model = "claude:mine".into();
        plain
            .roles
            .insert("sv.rtl_author".into(), role_entry("expert-model"));
        let agent = resolve_state_agent(&plain, &state, &assigned);
        assert_eq!(agent.role, "sv.rtl_author");
        assert_eq!(agent.pair.model, plain.resolve_model_alias("mine"));
        assert_eq!(agent.pair.harness, "claude");
    }

    #[test]
    fn durations_parse_in_compact_and_worded_forms() {
        assert_eq!(parse_duration_secs("79h51m36s."), Some(287_496));
        assert_eq!(parse_duration_secs("1h 30m"), Some(5400));
        assert_eq!(parse_duration_secs("45 seconds"), Some(45));
        assert_eq!(parse_duration_secs("2 hours and more"), Some(7200));
        assert_eq!(parse_duration_secs("30"), Some(30));
        assert_eq!(parse_duration_secs("soon"), None);
    }

    #[test]
    fn clock_times_parse_with_and_without_zone() {
        assert_eq!(
            parse_clock_time("6:50am (America/Chicago)"),
            Some(ClockTime {
                hour: 6,
                minute: 50,
                time_zone: Some("America/Chicago".into())
            })
        );
        assert_eq!(parse_clock_time("3pm").map(|c| c.hour), Some(15));
        assert_eq!(parse_clock_time("12am").map(|c| c.hour), Some(0));
        assert_eq!(
            parse_clock_time("18:05").map(|c| (c.hour, c.minute)),
            Some((18, 5))
        );
        assert_eq!(parse_clock_time("5"), None);
        assert_eq!(parse_clock_time("in 5m"), None);
        // A hostile zone string is never passed to the environment.
        assert_eq!(
            parse_clock_time("6am ($(rm -rf /))").and_then(|c| c.time_zone),
            None
        );
    }

    #[test]
    fn next_occurrence_is_always_in_the_future() {
        assert_eq!(next_occurrence(1000, 3600, 7200), 1000 + 3600);
        assert_eq!(next_occurrence(1000, 7200, 3600), 1000 + 82_800);
        assert_eq!(next_occurrence(1000, 3600, 3600), 1000 + 86_400);
    }

    #[test]
    fn probe_schedule_grows_and_repeats_its_last_value() {
        let schedule = [300, 900, 1800];
        assert_eq!(probe_delay_secs(&schedule, 0), 300);
        assert_eq!(probe_delay_secs(&schedule, 2), 1800);
        assert_eq!(probe_delay_secs(&schedule, 9), 1800);
        assert_eq!(probe_delay_secs(&[], 3), 300);
    }
}
