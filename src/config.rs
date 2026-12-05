use crate::permissions::{PermissionMode, PermissionsConfig};
use crate::state_machine::{
    StateDefinition, StateMachine, StepKind, TestStrategy, TransitionPolicy,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to parse prism.config.toml: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("failed to serialize prism.config.toml: {0}")]
    Serialize(#[from] toml::ser::Error),
}

/// `[runner] max_run_usd` as written in the configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RunCap {
    /// Not written: unlimited, shown as "not set".
    Unset,
    /// `-1`: unlimited on purpose.
    Unlimited,
    /// A positive cap in USD.
    Usd(f64),
}

impl RunCap {
    /// Interpret the raw value; the error text is what the person sees.
    pub fn from_raw(raw: Option<f64>) -> Result<Self, String> {
        match raw {
            None => Ok(RunCap::Unset),
            Some(v) if v.is_finite() && v == -1.0 => Ok(RunCap::Unlimited),
            Some(v) if v.is_finite() && v > 0.0 => Ok(RunCap::Usd(v)),
            Some(v) => Err(format!(
                "`[runner] max_run_usd = {v}` is not valid: use a positive amount in USD (for example 50.0), -1 for unlimited, or remove the line"
            )),
        }
    }

    /// The limit in USD, when there is one.
    pub fn limit(self) -> Option<f64> {
        match self {
            RunCap::Usd(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum ConfigValidationError {
    #[error("{message}")]
    InvalidRunCap { message: String },
    #[error("state machine '{machine}' has no states configured")]
    EmptyStates { machine: String },
    #[error("state machine '{machine}' contains an empty state id")]
    EmptyStateId { machine: String },
    #[error("duplicate state id '{state_id}' in '{machine}' state machine")]
    DuplicateStateId { machine: String, state_id: String },
    #[error("agent spec '{path}' for state '{machine}.{state_id}' does not exist")]
    MissingAgentSpec {
        machine: String,
        state_id: String,
        path: String,
    },
    #[error("agent spec '{path}' for state '{machine}.{state_id}' is empty or unreadable")]
    InvalidAgentSpec {
        machine: String,
        state_id: String,
        path: String,
    },
    #[error("agents directory '{path}' is missing or unreadable")]
    MissingAgentsDir { path: String },
    #[error("agent spec file '{path}' is empty or unreadable")]
    UnreadableAgentFile { path: String },
    #[error(
        "state machine '{machine}' has no rework target: merge conflicts, merge-gate failures and review failures need a state to return to (add `rework_target = true` or `role = \"implement\"` to the state that writes the code, or name it 'make_it_green')"
    )]
    MissingImplementRole { machine: String },
    #[error(
        "state machine '{machine}' has no ticket-scope agent or commands step, so no ticket could ever be worked on"
    )]
    NoWorkStep { machine: String },
    #[error(
        "state '{machine}.{state_id}' has scope 'milestone' but is not the last state; at most one milestone-scope state is allowed and it must come last"
    )]
    MisplacedMilestoneState { machine: String, state_id: String },
    #[error(
        "state '{machine}.{state_id}' has scope 'milestone', which only the default flow ([state_machines.implementation]) may hold"
    )]
    MilestoneStateInExtraFlow { machine: String, state_id: String },
    #[error("state '{machine}.{state_id}' has on_fail = '{target}', which is {problem}")]
    InvalidOnFail {
        machine: String,
        state_id: String,
        target: String,
        problem: String,
    },
    #[error("state '{machine}.{state_id}' is a commands step without required_commands or required_failing_commands")]
    EmptyCommandsStep { machine: String, state_id: String },
    #[error("{origin} names unknown harness '{harness}' (expected opencode, pi, claude, antigravity, codex or custom)")]
    UnknownHarness { origin: String, harness: String },
    #[error("{origin} has an empty harness or model")]
    IncompleteAgentPair { origin: String },
    #[error("{message}")]
    InvalidDesign { message: String },
    #[error("{message}")]
    InvalidEscalation { message: String },
    #[error("fallbacks form a cycle: {chain}")]
    FallbackCycle { chain: String },
    #[error("[[fallbacks]] lists {harness}/{model} more than once")]
    DuplicateFallback { harness: String, model: String },
    #[error(
        "{origin} names model '{model}', which the [models] policy does not permit ({reason})"
    )]
    ModelNotPermitted {
        origin: String,
        model: String,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationReport {
    pub active_harness: String,
    pub planning_states: usize,
    pub implementation_states: usize,
    pub verified_agent_specs: Vec<String>,
    pub additional_agent_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrismConfig {
    pub harness: HarnessConfig,
    pub planning: PlanningConfig,
    pub context_limits: HashMap<String, usize>,
    pub git: GitConfig,
    pub ui: UiConfig,
    #[serde(default)]
    pub models: Option<ModelsConfig>,
    #[serde(default)]
    pub standup_review: Option<StandupReviewConfig>,
    /// Optional `[runner]` tuning (step cap, provider back-off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<RunnerConfig>,
    /// Optional `[acceptance]`: the release-acceptance stage that runs once the final milestone
    /// passed (see [`AcceptanceConfig`]). Absent = the defaults (enabled, unattended).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<AcceptanceConfig>,
    /// Optional `[design]`: the UI guide agents follow when they build or review a graphical app
    /// (see [`DesignConfig`]). Absent = PRISM's own guide, phone pass on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<DesignConfig>,
    /// Optional `[budget]`: the switch for cost tracking and limits (see [`BudgetConfig`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetConfig>,
    /// Optional `[pricing]`: where model prices come from (see [`PricingConfig`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<PricingConfig>,
    /// Optional `[roles.<role>]`: the agent (harness + model) that runs every state with that
    /// role, and what to use when it runs out of usage. Roles without an entry behave as before
    /// (`[harness].active` plus the state's or ticket's model).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub roles: HashMap<String, RoleConfig>,
    /// Optional `[[fallbacks]]`: a flat one-to-one table from an agent pair to the pair used while
    /// the first is out of usage (`to = "none"` = wait).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<FallbackRule>,
    /// Optional `[ladders]`: per harness, the rungs (`harness:model`, cheapest first) a ticket
    /// climbs when PRISM promotes it (see [`crate::escalation`]). Claude has a default ladder.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub ladders: HashMap<String, Vec<String>>,
    /// Optional `[escalation]`: when and how far a ticket is promoted up its ladder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation: Option<crate::escalation::EscalationConfig>,
    /// Optional `[harnesses.<kind>]`: per-harness settings for runs that use several harnesses.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub harnesses: HashMap<String, HarnessOverride>,
    pub state_machines: DualStateMachineConfig,
    /// Optional `[permissions]`: what agents may run (see [`PermissionsConfig`]). Absent = the
    /// default, `project_commands`; a legacy `[harness].claude_permission_mode = "bypassPermissions"`
    /// still means `allow_everything`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionsConfig>,
    /// Optional `[preflight]`: what the command preflight rewrote (see [`crate::preflight`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight: Option<crate::preflight::PreflightRecord>,
    /// Optional `[scopes]`: scoped work on very large repositories (see [`crate::scope`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scopes: Option<crate::scope::ScopesConfig>,
    /// Optional `[packs]`: the add-on packs this project uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packs: Option<PacksConfig>,
    /// Optional `[domains."<glob>"]`: file globs a person assigns to a domain and flow.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub domains: std::collections::BTreeMap<String, DomainRule>,
}

/// `[budget]`: cost tracking and limits as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetConfig {
    /// `true` (default). `false` switches cost tracking and limits off: no spending cap is
    /// enforced (and no pause happens), the planner makes no cost estimate or cap proposal, no
    /// budget cards or requests appear and no prices are fetched. What the harnesses report as
    /// cost is still recorded quietly in the run state. Not the same as `max_run_usd = -1`
    /// (no cap, but costs are still shown).
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for BudgetConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Where model prices come from (`[pricing] source`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PricingSource {
    /// The public models.dev table (`https://models.dev/api.json`). The default.
    #[default]
    #[serde(rename = "models.dev")]
    ModelsDev,
    /// The `aws` CLI's Bedrock price list, models.dev for everything it does not cover.
    #[serde(rename = "aws")]
    Aws,
    /// A custom JSON in the models.dev format at `[pricing] url`.
    #[serde(rename = "url")]
    Url,
    /// Only `.prism/pricing.toml`.
    #[serde(rename = "file")]
    File,
    /// No prices; estimates use recorded run costs only.
    #[serde(rename = "none")]
    None,
}

impl PricingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            PricingSource::ModelsDev => "models.dev",
            PricingSource::Aws => "aws",
            PricingSource::Url => "url",
            PricingSource::File => "file",
            PricingSource::None => "none",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "models.dev" | "modelsdev" | "models-dev" => Some(PricingSource::ModelsDev),
            "aws" => Some(PricingSource::Aws),
            "url" => Some(PricingSource::Url),
            "file" => Some(PricingSource::File),
            "none" | "off" => Some(PricingSource::None),
            _ => None,
        }
    }
}

/// Default `[pricing].refresh_hours`.
pub const DEFAULT_PRICING_REFRESH_HOURS: u64 = 24;

/// `[pricing]`: the price source, its URL (for `source = "url"`) and how often to refresh it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricingConfig {
    #[serde(default)]
    pub source: PricingSource,
    /// A models.dev-format JSON, for `source = "url"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Fetch again when the cached table is older than this many hours (default 24).
    #[serde(default = "default_pricing_refresh_hours")]
    pub refresh_hours: u64,
}

fn default_pricing_refresh_hours() -> u64 {
    DEFAULT_PRICING_REFRESH_HOURS
}

impl Default for PricingConfig {
    fn default() -> Self {
        Self {
            source: PricingSource::default(),
            url: None,
            refresh_hours: DEFAULT_PRICING_REFRESH_HOURS,
        }
    }
}

/// How bad an acceptance issue is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    Major,
    Minor,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Critical => "critical",
            Severity::Major => "major",
            Severity::Minor => "minor",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "critical" => Some(Severity::Critical),
            "major" => Some(Severity::Major),
            "minor" => Some(Severity::Minor),
            _ => None,
        }
    }

    /// True when `self` is at or above `floor` in seriousness (critical > major > minor).
    pub fn at_or_above(self, floor: Severity) -> bool {
        self <= floor
    }
}

/// `[acceptance].mode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptanceMode {
    /// Issues at or above `auto_fix` go to the planner without asking.
    #[default]
    Unattended,
    /// A person approves which issues are planned.
    Approval,
}

/// `[acceptance]`: the release-acceptance stage after the final milestone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceConfig {
    /// Run the stage. Default true.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// `"unattended"` (default) or `"approval"`.
    #[serde(default)]
    pub mode: AcceptanceMode,
    /// Most walkthrough rounds (default 3).
    #[serde(default = "default_acceptance_rounds")]
    pub max_rounds: u32,
    /// Issues at or above this severity are fixed automatically (default `major`: critical and
    /// major; minor are only reported).
    #[serde(default = "default_auto_fix")]
    pub auto_fix: Severity,
    /// Pins the reviewer's model (else the `high_stakes_review` role's, else the milestone
    /// check's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Prefix of the release tag (`<prefix><version>`).
    #[serde(default = "default_release_tag_prefix")]
    pub release_tag_prefix: String,
}

fn default_acceptance_rounds() -> u32 {
    3
}

fn default_auto_fix() -> Severity {
    Severity::Major
}

fn default_release_tag_prefix() -> String {
    "prism-release-".to_string()
}

impl Default for AcceptanceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: AcceptanceMode::Unattended,
            max_rounds: default_acceptance_rounds(),
            auto_fix: default_auto_fix(),
            model: None,
            release_tag_prefix: default_release_tag_prefix(),
        }
    }
}

/// `[design].system` value for PRISM's own UI guide (the default).
pub const DESIGN_SYSTEM_PRISM: &str = "prism";
/// `[design].system` value for no UI guidance at all.
pub const DESIGN_SYSTEM_NONE: &str = "none";

/// `[design]`: which UI guide the agents that build or review a graphical app follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignConfig {
    /// `"prism"` (default): PRISM's guide, tokens and style check (`.prism/design/prism/`).
    /// `"none"`: no UI guidance in any prompt. Anything else is a project-relative path to the
    /// project's own guide, a markdown file (for example `docs/design-system.md`).
    #[serde(default = "default_design_system")]
    pub system: String,
    /// Reviews, milestone checks and release acceptance also try every screen at phone width
    /// (390 x 844, touch). Default true.
    #[serde(default = "default_true")]
    pub phone: bool,
}

fn default_design_system() -> String {
    DESIGN_SYSTEM_PRISM.to_string()
}

impl Default for DesignConfig {
    fn default() -> Self {
        Self {
            system: default_design_system(),
            phone: true,
        }
    }
}

impl DesignConfig {
    /// The problem with `system`, if any: a path must be relative, stay inside the project and
    /// name a markdown file.
    pub fn problem(&self) -> Option<String> {
        let system = self.system.trim();
        if system.is_empty() {
            return Some("[design] system is empty (use \"prism\", \"none\" or a path)".into());
        }
        if system == DESIGN_SYSTEM_PRISM || system == DESIGN_SYSTEM_NONE {
            return None;
        }
        let path = Path::new(system);
        if path.is_absolute() || system.starts_with('/') || system.starts_with('\\') {
            return Some(format!(
                "[design] system '{system}' must be a relative path"
            ));
        }
        if system.split(['/', '\\']).any(|part| part == "..") {
            return Some(format!(
                "[design] system '{system}' must stay inside the project"
            ));
        }
        if !system.to_ascii_lowercase().ends_with(".md") {
            return Some(format!(
                "[design] system '{system}' must be \"prism\", \"none\" or a markdown file (.md)"
            ));
        }
        None
    }
}

/// A harness plus a model: what actually runs a dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentPair {
    pub harness: String,
    pub model: String,
}

impl AgentPair {
    pub fn new(harness: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            harness: harness.into(),
            model: model.into(),
        }
    }

    /// `harness/model`, for messages.
    pub fn label(&self) -> String {
        format!("{} / {}", self.harness, self.model)
    }
}

/// Where to go when an agent pair runs out of usage: another pair, or `"none"` (wait).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FallbackTarget {
    /// Wait for the pair to become available again (`"none"`; `"wait"` is accepted too).
    None,
    Pair(AgentPair),
}

impl Serialize for FallbackTarget {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            FallbackTarget::None => serializer.serialize_str("none"),
            FallbackTarget::Pair(pair) => pair.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for FallbackTarget {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Word(String),
            Pair(AgentPair),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Pair(pair) => Ok(FallbackTarget::Pair(pair)),
            Raw::Word(word) => match word.trim().to_ascii_lowercase().as_str() {
                "none" | "wait" => Ok(FallbackTarget::None),
                other => Err(serde::de::Error::custom(format!(
                    "a fallback is `{{ harness = \"...\", model = \"...\" }}` or \"none\", not \"{other}\""
                ))),
            },
        }
    }
}

/// `[roles.<role>]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleConfig {
    /// Harness that runs this role. Unset = `[harness].active`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// Model (ID or `[models.aliases]` alias) that runs this role. Unset = the state's `model`,
    /// else the ticket's model, as without a role entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// What this role uses when its pair runs out: a pair, or `"none"` to wait. Wins over
    /// `[[fallbacks]]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<FallbackTarget>,
    /// The ladder this role climbs when a ticket is promoted (`harness:model` rungs, cheapest
    /// first), replacing `[ladders]` for this role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ladder: Option<Vec<String>>,
}

/// One `[[fallbacks]]` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackRule {
    pub harness: String,
    pub model: String,
    pub to: FallbackTarget,
}

/// `[harnesses.<kind>]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessOverride {
    /// Explicit binary for this harness. For the active harness `[harness].binary_path` is used
    /// when this is unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_path: Option<String>,
}

/// Canonical harness name (`agy` is `antigravity`; case and whitespace ignored).
pub fn normalize_harness_name(name: &str) -> String {
    match name.trim().to_ascii_lowercase().as_str() {
        "agy" => "antigravity".to_string(),
        other => other.to_string(),
    }
}

/// Harness names a `harness:model` prefix, `[roles]` and `[[fallbacks]]` may use.
pub const KNOWN_HARNESSES: [&str; 6] =
    ["opencode", "pi", "claude", "antigravity", "codex", "custom"];

/// Split a ticket model assignment written as `harness:model` into its parts. Anything whose
/// prefix is not a known harness name is a plain model (model IDs may contain colons).
pub fn split_harness_model(assignment: &str) -> (Option<String>, &str) {
    let trimmed = assignment.trim();
    if let Some((prefix, rest)) = trimmed.split_once(':') {
        let harness = normalize_harness_name(prefix);
        if KNOWN_HARNESSES.contains(&harness.as_str()) && !rest.trim().is_empty() {
            return (Some(harness), rest.trim());
        }
    }
    (None, trimmed)
}

/// Default `[runner].usage_probe_secs`.
pub const DEFAULT_USAGE_PROBE_SECS: [u64; 3] = [300, 900, 1800];

/// Default `[runner].max_usage_wait_secs` (48 hours).
pub const DEFAULT_MAX_USAGE_WAIT_SECS: u64 = 172_800;

fn default_usage_probe_secs() -> Vec<u64> {
    DEFAULT_USAGE_PROBE_SECS.to_vec()
}

/// Default `[runner].max_human_wait_secs` (4 hours). Long enough to answer a card after a break;
/// past it the run ends as blocked with its state saved (`prism resume` continues it) instead of
/// holding a terminal or a machine for a day.
pub const DEFAULT_MAX_HUMAN_WAIT_SECS: u64 = 14_400;

fn default_max_human_wait_secs() -> u64 {
    DEFAULT_MAX_HUMAN_WAIT_SECS
}

fn default_max_usage_wait_secs() -> u64 {
    DEFAULT_MAX_USAGE_WAIT_SECS
}

/// Default state-machine dispatches per ticket in one run before it escalates with `step_cap`.
pub const DEFAULT_MAX_STEPS_PER_TICKET: usize = 16;

/// Default waits (seconds) between retries when the model provider is unavailable.
pub const DEFAULT_BACKOFF_SECS: [u64; 3] = [30, 120, 480];

/// Default character budget for the board sections injected into each agent prompt.
pub const DEFAULT_THREAD_BUDGET_CHARS: usize = 2400;

/// Default number of QA regressions of one ticket before it escalates with `rework_loop`.
pub const DEFAULT_MAX_QA_ROUNDS: u32 = 3;

/// Tools passed to Claude Code with `--tools` unless `[harness].claude_tools` overrides them.
pub const DEFAULT_CLAUDE_TOOLS: [&str; 6] = ["Bash", "Edit", "Read", "Write", "Glob", "Grep"];

/// Requirements document mentioned in agent prompts when `[planning].spec_path` is unset.
pub const DEFAULT_SPEC_PATH: &str = "docs/PRD.md";

/// `[runner]` section: limits that keep an unattended run from stopping needlessly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunnerConfig {
    /// Agent dispatches allowed per ticket in one run. Harness retries, provider back-off retries,
    /// merge-conflict requeues and merge-gate regressions do not count against it.
    #[serde(default = "default_max_steps_per_ticket")]
    pub max_steps_per_ticket: usize,
    /// Waits (seconds) between retries when the harness fails because the provider is rate limited,
    /// overloaded, out of quota or has an expired login. One retry per entry; then the ticket blocks
    /// with escalation kind `harness_unavailable`.
    #[serde(default = "default_backoff_secs")]
    pub backoff_secs: Vec<u64>,
    /// Hard character budget for the board sections (`Ticket thread`, `Parent handoffs`,
    /// `In progress elsewhere`) injected into each agent prompt.
    #[serde(default = "default_thread_budget_chars")]
    pub thread_budget_chars: usize,
    /// QA regressions of one ticket before it escalates with kind `rework_loop` instead of being
    /// dispatched for another round. 0 disables the limit.
    #[serde(default = "default_max_qa_rounds")]
    pub max_qa_rounds: u32,
    /// Autonomous planner interventions allowed per ticket or milestone before it is left for a
    /// human. 0 disables the planner pass.
    #[serde(default = "default_max_replans_per_subject")]
    pub max_replans_per_subject: u32,
    /// Times the high-stakes reviewer's findings on one milestone (or integration ticket) go to
    /// the planner, each a new round with its own `max_replans_per_subject` allowance, before the
    /// next finding goes to a person with a card summarising all rounds. 0 disables the limit.
    #[serde(default = "default_max_review_rounds_per_milestone")]
    pub max_review_rounds_per_milestone: u32,
    /// Planner interventions a ticket created by a planner `split` or `add_tickets` starts with
    /// (at least 1, at most `max_replans_per_subject`): a replacement of a ticket that used up
    /// its own allowance still gets room to be helped.
    #[serde(default = "default_max_replans_after_split")]
    pub max_replans_after_split: u32,
    /// Planner interventions in total for one original ticket and everything split from it, so
    /// endless re-splitting ends with a human. Reset when a human resolves a member.
    #[serde(default = "default_max_replans_per_lineage")]
    pub max_replans_per_lineage: u32,
    /// Planner interventions in total for the fix tickets of ONE acceptance round and
    /// everything split from them (their own lineage, apart from the last milestone's).
    #[serde(default = "default_max_replans_per_lineage")]
    pub max_replans_per_acceptance_round: u32,
    /// When set, passed to Claude Code as `--max-budget-usd` for every dispatch. A dispatch stopped
    /// by the budget escalates with kind `budget_exceeded` (planner-resolvable, like the step cap).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_budget_usd_per_dispatch: Option<f64>,
    /// The most the run may spend (the sum of the cost the harnesses reported for it): once
    /// reached no new dispatch starts, the ones in flight finish, and the run pauses with a card
    /// for a person. `-1` = unlimited (explicit), a positive number = the cap in USD, unset =
    /// unlimited too (shown as "not set"). `0` and other negative numbers are a configuration
    /// error. Only a person changes it (Settings, `prism budget set|approve|raise`); an agent can
    /// only file a budget request (see `budget`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_run_usd: Option<f64>,
    /// `"resume"` (default): when the same role is dispatched again for a ticket, continue that
    /// agent's harness session with a short delta prompt. `"fresh"`: always start a new agent.
    #[serde(default)]
    pub session_reuse: SessionReuse,
    /// A session idle for longer than this starts fresh (default 3300, just under the 1-hour
    /// prompt cache: after that a resume re-reads the whole history at full price).
    #[serde(default = "default_resume_max_idle_secs")]
    pub resume_max_idle_secs: u64,
    /// A session whose last dispatch reported more context than this starts fresh, so an
    /// oversized history is not re-read on every turn.
    #[serde(default = "default_resume_max_context_tokens")]
    pub resume_max_context_tokens: u64,
    /// Seconds between availability probes of an agent pair that ran out of usage without saying
    /// when it resets. One probe per entry; the last value repeats.
    #[serde(default = "default_usage_probe_secs")]
    pub usage_probe_secs: Vec<u64>,
    /// Longest total wait for one exhausted pair. Past it the tickets waiting on that pair block
    /// for a human with kind `harness_unavailable`. 0 = never wait.
    #[serde(default = "default_max_usage_wait_secs")]
    pub max_usage_wait_secs: u64,
    /// When everything left waits for a person (a blocked ticket, work to do or submit, a gate),
    /// the run stays alive this long and applies resolutions as they arrive through the inbox.
    /// Past it the run ends as blocked. 0 = end at once.
    #[serde(default = "default_max_human_wait_secs")]
    pub max_human_wait_secs: u64,
    /// When set, the moment a dispatch hits a usage limit one tiny prompt is sent through this
    /// pair and the capture records whether it has a separate or a shared allowance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_cross_check: Option<AgentPair>,
    /// Timeout (seconds) of one gate, setup or prerequisite command. Unset = 1800 (30 minutes). The
    /// `PRISM_CMD_TIMEOUT_SECS` environment variable overrides it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_timeout_secs: Option<u64>,
    /// Gate lint: text patterns (case-insensitive) that must not appear in the project's
    /// end-to-end test files, because they mean the tests drive a fake of the app instead of the
    /// real one (`__TAURI_INTERNALS__`, `mockIPC`, `fake backend`). PRISM scans the files itself
    /// at the merge gate; a match fails the gate with the file, line and pattern. Added to the
    /// plan's own list (`conventions.e2e_forbidden_patterns`, filled by the scaffold). Empty =
    /// only the plan's list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub e2e_forbidden_patterns: Vec<String>,
    /// Globs (relative to the checkout; `*`, `**`, `?`) of the end-to-end test files the lint
    /// scans. Added to the plan's `conventions.e2e_test_globs`; when both are empty the paths
    /// named in `conventions.test_location` are used, except component-harness locations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub e2e_test_globs: Vec<String>,
    /// Milestone `app_smoke`: a command that launches the real built app and writes a screenshot
    /// to the path given as `{screenshot}` in the command (`.prism/state/milestones/<id>/app.png`).
    /// PRISM checks the image exists and is not blank and fails the milestone otherwise. Overrides
    /// the plan's `conventions.app_smoke` (the scaffold's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_smoke: Option<String>,
    /// Residue kept from a finished scratch folder (`$PRISM_SCRATCH`) in
    /// `.prism/state/scratch-archive/<name>/` for debugging: files up to this many bytes in
    /// total, logs first (newest first). The rest of the folder is deleted when its ticket,
    /// milestone check or planner subject is finished. Default 1 MiB.
    #[serde(default = "default_scratch_keep_bytes")]
    pub scratch_keep_bytes: u64,
    /// A scratch folder larger than this at the end of a dispatch raises a board note for its
    /// ticket (build output belongs in the worktree, not in scratch). 0 disables. Default 2 GiB.
    #[serde(default = "default_scratch_warn_bytes")]
    pub scratch_warn_bytes: u64,
    /// Heavy commands (end-to-end suites, release builds, base checks) allowed to run at once,
    /// apart from `max_parallel` agents; the rest wait for a slot. 0 = no limit. Default 2.
    #[serde(default = "default_max_parallel_heavy")]
    pub max_parallel_heavy: usize,
    /// Which commands are heavy: substrings of the command line, or globs with `*` / `?`. Empty =
    /// the defaults (`cargo test`, `--release`, `test:e2e`, `e2e`, `playwright`, `tauri build`). A
    /// command entry `{ command = "...", heavy = true }` is heavy whatever this says.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heavy_commands: Vec<String>,
    /// A heavy command that is both a QA required command and a merge-gate command runs once, at
    /// the merge gate (the QA step records it as deferred); a failure there goes back to the
    /// implementer with the output. Default true.
    #[serde(default = "default_true")]
    pub dedupe_gate_commands: bool,
    /// Write boundary at the merge: a ticket with `owned_paths` whose diff touches a file outside
    /// them (lockfiles and `.prism/` excepted) goes back to its implementer with the files named.
    /// Tickets without `owned_paths` are never checked. Default true.
    #[serde(default = "default_true")]
    pub enforce_owned_paths: bool,
    /// Longest wait (seconds) for a quiet moment (nothing else heavy running) before a failure
    /// that looks like a timeout is re-checked on the integration branch. Default 900.
    #[serde(default = "default_quiet_wait_secs")]
    pub quiet_wait_secs: u64,
    /// What happens to a decision that comes with a recommended option. `"recommended"` (default):
    /// PRISM applies the recommended option itself, records it in the specification and tells
    /// Agent Chat (a person can override it later). `"ask"`: every decision goes to a person.
    #[serde(default)]
    pub auto_decide: AutoDecide,
}

/// `[runner].auto_decide`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoDecide {
    /// Apply the recommended option of a decision.
    #[default]
    Recommended,
    /// Ask a person for every decision.
    Ask,
}

fn default_max_parallel_heavy() -> usize {
    crate::heavy::DEFAULT_MAX_PARALLEL_HEAVY
}

fn default_quiet_wait_secs() -> u64 {
    crate::heavy::DEFAULT_QUIET_WAIT_SECS
}

fn default_scratch_keep_bytes() -> u64 {
    crate::scratch::DEFAULT_KEEP_BYTES
}

fn default_scratch_warn_bytes() -> u64 {
    crate::scratch::DEFAULT_WARN_BYTES
}

/// `[runner].session_reuse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionReuse {
    #[default]
    Resume,
    Fresh,
}

/// Default `[runner].resume_max_idle_secs`.
pub const DEFAULT_RESUME_MAX_IDLE_SECS: u64 = 3300;

/// Default `[runner].resume_max_context_tokens`.
pub const DEFAULT_RESUME_MAX_CONTEXT_TOKENS: u64 = 150_000;

fn default_resume_max_idle_secs() -> u64 {
    DEFAULT_RESUME_MAX_IDLE_SECS
}

fn default_resume_max_context_tokens() -> u64 {
    DEFAULT_RESUME_MAX_CONTEXT_TOKENS
}

impl Default for RunnerConfig {
    fn default() -> Self {
        Self {
            max_steps_per_ticket: DEFAULT_MAX_STEPS_PER_TICKET,
            backoff_secs: DEFAULT_BACKOFF_SECS.to_vec(),
            thread_budget_chars: DEFAULT_THREAD_BUDGET_CHARS,
            max_qa_rounds: DEFAULT_MAX_QA_ROUNDS,
            max_replans_per_subject: crate::runner::MAX_REPLANS_PER_SUBJECT,
            max_review_rounds_per_milestone: default_max_review_rounds_per_milestone(),
            max_replans_after_split: default_max_replans_after_split(),
            max_replans_per_lineage: default_max_replans_per_lineage(),
            max_replans_per_acceptance_round: default_max_replans_per_lineage(),
            max_budget_usd_per_dispatch: None,
            max_run_usd: None,
            session_reuse: SessionReuse::Resume,
            resume_max_idle_secs: DEFAULT_RESUME_MAX_IDLE_SECS,
            resume_max_context_tokens: DEFAULT_RESUME_MAX_CONTEXT_TOKENS,
            usage_probe_secs: DEFAULT_USAGE_PROBE_SECS.to_vec(),
            max_usage_wait_secs: DEFAULT_MAX_USAGE_WAIT_SECS,
            max_human_wait_secs: DEFAULT_MAX_HUMAN_WAIT_SECS,
            limit_cross_check: None,
            command_timeout_secs: None,
            e2e_forbidden_patterns: Vec::new(),
            e2e_test_globs: Vec::new(),
            app_smoke: None,
            scratch_keep_bytes: default_scratch_keep_bytes(),
            scratch_warn_bytes: default_scratch_warn_bytes(),
            max_parallel_heavy: default_max_parallel_heavy(),
            heavy_commands: Vec::new(),
            dedupe_gate_commands: true,
            enforce_owned_paths: true,
            quiet_wait_secs: default_quiet_wait_secs(),
            auto_decide: AutoDecide::default(),
        }
    }
}

fn default_max_steps_per_ticket() -> usize {
    DEFAULT_MAX_STEPS_PER_TICKET
}

fn default_backoff_secs() -> Vec<u64> {
    DEFAULT_BACKOFF_SECS.to_vec()
}

fn default_thread_budget_chars() -> usize {
    DEFAULT_THREAD_BUDGET_CHARS
}

fn default_max_qa_rounds() -> u32 {
    DEFAULT_MAX_QA_ROUNDS
}

fn default_max_replans_per_subject() -> u32 {
    crate::runner::MAX_REPLANS_PER_SUBJECT
}

fn default_max_review_rounds_per_milestone() -> u32 {
    5
}

fn default_max_replans_after_split() -> u32 {
    2
}

fn default_max_replans_per_lineage() -> u32 {
    6
}

fn default_claude_tools() -> Vec<String> {
    DEFAULT_CLAUDE_TOOLS.iter().map(|t| t.to_string()).collect()
}

/// Default for `[planning].max_critical_path_ratio`.
pub const DEFAULT_MAX_CRITICAL_PATH_RATIO: f64 = 0.4;

fn default_max_critical_path_ratio() -> f64 {
    DEFAULT_MAX_CRITICAL_PATH_RATIO
}

fn default_spec_path() -> String {
    DEFAULT_SPEC_PATH.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelEndpointConfig {
    #[serde(default = "default_endpoint_provider")]
    pub provider: String,
    #[serde(default)]
    pub display_name: Option<String>,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub family: Option<String>,
    #[serde(default)]
    pub api_key_file: Option<String>,
    #[serde(default)]
    pub context_window: Option<usize>,
    #[serde(default)]
    pub max_output: Option<usize>,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub tools: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelsConfig {
    /// Allowed model IDs. Empty permits all discovered/configured models.
    #[serde(default)]
    pub allowed: Vec<String>,
    /// Explicitly denied model IDs (applied after allowlist).
    #[serde(default)]
    pub denied: Vec<String>,
    /// Logical tier aliases (e.g., `planning`, `fast`, `balanced`, `reasoning`, `e2e_vision`).
    #[serde(default)]
    pub aliases: HashMap<String, String>,
    /// Optional custom CLI command tokens to discover models for custom harnesses.
    #[serde(default)]
    pub list_models_command: Option<Vec<String>>,
    /// Optional advisor model for supported harnesses (e.g. Claude Code `--advisor <model>`).
    /// Also falls back to `[models.aliases].advisor` when unset.
    #[serde(default)]
    pub advisor_model: Option<String>,
    /// Configured OpenAI-compatible or custom model endpoints.
    #[serde(default)]
    pub endpoints: HashMap<String, ModelEndpointConfig>,
}

impl ModelsConfig {
    /// Resolve a logical tier alias (e.g., `"fast"` -> `"inkling-2-mini"`) deterministically,
    /// guarding against cyclic alias definitions.
    pub fn resolve_alias(&self, model_or_alias: &str) -> String {
        let mut current = model_or_alias.trim().to_string();
        if current.is_empty() {
            return current;
        }
        let mut visited = HashSet::new();
        for _ in 0..8 {
            if !visited.insert(current.clone()) {
                break;
            }
            match self.aliases.get(&current) {
                Some(next) if !next.trim().is_empty() => {
                    current = next.trim().to_string();
                }
                _ => break,
            }
        }
        current
    }

    /// Resolve the configured advisor model (explicit `[models].advisor_model` or `[models.aliases].advisor`).
    pub fn resolve_advisor_model(&self) -> Option<String> {
        let raw = self
            .advisor_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.aliases
                    .get("advisor")
                    .map(String::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })?;
        let resolved = self.resolve_alias(raw);
        if resolved.is_empty() {
            None
        } else {
            Some(resolved)
        }
    }

    /// Look up a configured endpoint by alias, endpoint key, or endpoint model ID.
    pub fn resolve_endpoint(&self, model_or_alias: &str) -> Option<(&str, &ModelEndpointConfig)> {
        let trimmed = model_or_alias.trim();
        let resolved = self.resolve_alias(trimmed);
        if let Some((k, ep)) = self.endpoints.get_key_value(resolved.as_str()) {
            return Some((k.as_str(), ep));
        }
        if let Some((k, ep)) = self.endpoints.get_key_value(trimmed) {
            return Some((k.as_str(), ep));
        }
        self.endpoints
            .iter()
            .find(|(_, ep)| ep.model.trim() == resolved || ep.model.trim() == trimmed)
            .map(|(k, ep)| (k.as_str(), ep))
    }

    /// Deterministically compute the effective selectable model pool:
    /// `(discovered ∩ allowed) − denied` (where an empty `allowed` permits all `discovered`).
    pub fn compute_effective_pool(&self, discovered: &[String]) -> Vec<String> {
        let mut allowed_set: HashSet<String> = HashSet::new();
        for item in &self.allowed {
            let trimmed = item.trim();
            if !trimmed.is_empty() {
                allowed_set.insert(trimmed.to_string());
                let resolved = self.resolve_alias(trimmed);
                if !resolved.is_empty() {
                    allowed_set.insert(resolved);
                }
            }
        }

        let mut denied_set: HashSet<String> = HashSet::new();
        for item in &self.denied {
            let trimmed = item.trim();
            if !trimmed.is_empty() {
                denied_set.insert(trimmed.to_string());
                let resolved = self.resolve_alias(trimmed);
                if !resolved.is_empty() {
                    denied_set.insert(resolved);
                }
            }
        }

        let enforce_allowlist = !allowed_set.is_empty();
        let mut seen = HashSet::new();
        let mut pool = Vec::new();

        for raw in discovered {
            let model = raw.trim();
            if model.is_empty() {
                continue;
            }
            let resolved = self.resolve_alias(model);
            if resolved.is_empty() {
                continue;
            }
            if enforce_allowlist && !allowed_set.contains(&resolved) && !allowed_set.contains(model)
            {
                continue;
            }
            if denied_set.contains(&resolved) || denied_set.contains(model) {
                continue;
            }
            if seen.insert(resolved.clone()) {
                pool.push(resolved);
            }
        }

        pool.sort();
        pool
    }

    /// Return true if a requested model or alias is explicitly denied by policy.
    pub fn is_explicitly_denied(&self, model_or_alias: &str) -> bool {
        let trimmed = model_or_alias.trim();
        let resolved = self.resolve_alias(trimmed);
        self.denied.iter().any(|d| {
            let dt = d.trim();
            let dr = self.resolve_alias(dt);
            dt == trimmed || dt == resolved || dr == trimmed || dr == resolved
        })
    }

    /// Return true if a requested model or alias satisfies the allowlist (empty allowlist permits all).
    pub fn is_in_allowlist(&self, model_or_alias: &str) -> bool {
        let non_empty_allowed: Vec<&str> = self
            .allowed
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if non_empty_allowed.is_empty() {
            return true;
        }
        let trimmed = model_or_alias.trim();
        let resolved = self.resolve_alias(trimmed);
        non_empty_allowed.iter().any(|a| {
            let ar = self.resolve_alias(a);
            *a == trimmed || *a == resolved || ar == trimmed || ar == resolved
        })
    }

    /// Return all alias entries whose resolved target is present in `effective_pool`.
    pub fn active_aliases(&self, effective_pool: &[String]) -> HashMap<String, String> {
        let pool_set: HashSet<&str> = effective_pool.iter().map(String::as_str).collect();
        let mut out = HashMap::new();
        for alias in self.aliases.keys() {
            let trimmed = alias.trim();
            if trimmed.is_empty() || self.is_explicitly_denied(trimmed) {
                continue;
            }
            let resolved = self.resolve_alias(trimmed);
            if pool_set.contains(resolved.as_str()) {
                out.insert(trimmed.to_string(), resolved);
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandupReviewConfig {
    /// Opt-in flag for automated milestone stand-up review reels (default: false).
    #[serde(default)]
    pub enabled: bool,
    /// Pluggable TTS narration engine (default: "kokoro"; "mock" supported for tests).
    #[serde(default = "default_tts_engine")]
    pub tts_engine: String,
    /// Voice identifier passed to the configured TTS engine (default: "af_heart").
    #[serde(default = "default_tts_voice")]
    pub tts_voice: String,
    /// Directory where milestone review artifacts and manifests are written.
    #[serde(default = "default_review_output_dir")]
    pub output_dir: String,
    /// Enforce that every ticket in the milestone's `required_tickets` is covered.
    #[serde(default = "default_true")]
    pub require_all_milestone_slices: bool,
}

impl Default for StandupReviewConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            tts_engine: default_tts_engine(),
            tts_voice: default_tts_voice(),
            output_dir: default_review_output_dir(),
            require_all_milestone_slices: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessConfig {
    /// Active harness: "opencode" | "pi" | "claude" | "antigravity" | "codex" | custom
    pub active: String,
    /// Optional explicit binary path override.
    pub binary_path: Option<String>,
    /// Skill names. Saved, but not used yet: no harness launch reads them (`prism doctor` warns
    /// and Settings says "not used yet").
    #[serde(default)]
    pub skills: Vec<String>,
    /// MCP server names. Saved, but not used yet: no harness launch reads them (`prism doctor`
    /// warns and Settings says "not used yet").
    #[serde(default)]
    pub mcp_servers: Vec<String>,
    /// Legacy Claude Code `--permission-mode` value; prefer `[permissions]`. Unset, `acceptEdits`
    /// and `bypassPermissions` are read through `[permissions]` (`bypassPermissions` is
    /// `allow_everything`); any other value (`plan`, `auto`) is passed to Claude Code unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_permission_mode: Option<String>,
    /// Claude Code only: launch without user-level MCP servers, slash commands and user settings
    /// (`--strict-mcp-config --disable-slash-commands --setting-sources project`). Measured fixed
    /// overhead per message drops from ~29k to ~8.7k tokens together with `claude_tools`.
    #[serde(default = "default_true")]
    pub claude_lean: bool,
    /// Claude Code only: tools passed as `--tools <comma-joined>`. Empty = do not pass the flag.
    #[serde(default = "default_claude_tools")]
    pub claude_tools: Vec<String>,
    /// Claude Code only: `owned` (the default) replaces Claude Code's system prompt with
    /// `.prism/prompts/shared/claude-system.md`, loads no setting files and gives each role only
    /// the tools it needs (a `claude_tools` list that differs from the default still wins);
    /// `default` keeps Claude Code's own system prompt.
    #[serde(default)]
    pub claude_call: ClaudeCall,
}

/// `[harness].claude_call`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClaudeCall {
    Default,
    #[default]
    Owned,
}

impl HarnessConfig {
    /// A `[harness]` section for `active` with every other key at its default.
    pub fn for_harness(active: impl Into<String>) -> Self {
        Self {
            active: active.into(),
            binary_path: None,
            skills: Vec::new(),
            mcp_servers: Vec::new(),
            claude_permission_mode: None,
            claude_lean: true,
            claude_tools: default_claude_tools(),
            claude_call: ClaudeCall::Owned,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanningConfig {
    /// Default model for Discovery, Spec, and right-hand Planning Chat.
    pub default_model: String,
    /// Default smallest model for vertical-slice execution tickets.
    pub default_execution_model: String,
    /// Enforce deeper scope deconstruction for broad prompts (e.g., "clone Microsoft Office").
    #[serde(default = "default_true")]
    pub generic_prompt_due_diligence: bool,
    /// Legacy and ignored: it was parsed and never used. Old configs keep parsing; the UI guide
    /// agents follow is chosen in `[design]`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ui_default_profile: String,
    /// `"e2e_only"` (default: implement -> qa -> milestone E2E, end-to-end/integration tests only)
    /// or `"tdd"` (failing tests first). Selects the implementation machine PRISM generates when
    /// `[state_machines.implementation]` lists no states, and the one new projects are created with.
    #[serde(default)]
    pub test_strategy: TestStrategy,
    /// Requirements document agents are pointed at (mentioned in prompts only when it exists).
    #[serde(default = "default_spec_path")]
    pub spec_path: String,
    /// Plans of 20 or more slices are asked to restructure when their longest dependency chain
    /// is longer than this share of the slice count.
    #[serde(default = "default_max_critical_path_ratio")]
    pub max_critical_path_ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitConfig {
    #[serde(default = "default_true")]
    pub use_worktrees: bool,
    pub worktree_root: String,
    pub stable_tag_prefix: String,
    /// Commands PRISM runs itself in a slice worktree after merging the integration branch into it and
    /// before merging the slice back. Empty means "reuse the `perform_qa` state's `required_commands`".
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::cmdspec::de_commands"
    )]
    pub merge_gate_commands: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    /// "light" | "dark+"
    pub theme: String,
    pub chrome_budget_px: u32,
    pub command_palette_shortcuts: Vec<String>,
    pub orthogonal_gantt_connectors: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DualStateMachineConfig {
    pub planning: SingleStateMachineConfig,
    /// When this section is missing or lists no states, the default machine for
    /// `[planning].test_strategy` is used (see [`PrismConfig::apply_test_strategy_default`]).
    #[serde(default)]
    pub implementation: SingleStateMachineConfig,
    /// Extra flows, keyed by id (`[state_machines.flows.<id>]`). A ticket whose `flow` names one
    /// runs that machine; every other ticket runs `implementation`, the default flow. Only the
    /// default flow may hold the milestone-scope state.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub flows: std::collections::BTreeMap<String, SingleStateMachineConfig>,
}

/// One file a flow requires as evidence (`[[state_machines.flows.<id>.evidence]]`): shown in the
/// ticket's Details (present or missing).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceSpec {
    /// What it is called in Details.
    pub name: String,
    /// Where it is: workspace-relative or inside the ticket's folder; `{ticket}` is the ticket id.
    pub path: String,
}

/// `[packs]`: which add-on packs this project uses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacksConfig {
    #[serde(default)]
    pub active: Vec<String>,
}

/// `[domains."<glob>"]`: a person's own file-glob rule for the domain and flow of a ticket's
/// files. It beats the globs a pack declares.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainRule {
    pub domain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<String>,
}

impl DualStateMachineConfig {
    /// The machine a ticket on `flow` runs; the default flow for none or an unknown id.
    pub fn flow(&self, flow: Option<&str>) -> &SingleStateMachineConfig {
        flow.map(str::trim)
            .and_then(|id| self.flows.get(id))
            .unwrap_or(&self.implementation)
    }

    /// Whether the app-only gates (the fake-backend lint, the milestone screenshot) apply to a
    /// ticket on `flow`: the default flow always, any other flow only when it says so.
    pub fn has_app_gates(&self, flow: Option<&str>) -> bool {
        match flow.map(str::trim).and_then(|id| self.flows.get(id)) {
            Some(machine) => machine.app_gates.unwrap_or(false),
            None => self.implementation.app_gates.unwrap_or(true),
        }
    }

    /// The ticket ids and flow ids of tickets that name a flow that is not configured, as plain
    /// sentences. A mistyped flow must never quietly run the default one.
    pub fn unknown_flow_problems<'a>(
        &self,
        tickets: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    ) -> Vec<String> {
        tickets
            .into_iter()
            .filter_map(|(id, flow)| {
                let flow = flow.map(str::trim).filter(|f| !f.is_empty())?;
                (!self.flows.contains_key(flow)).then(|| {
                    let known: Vec<&str> = self.flows.keys().map(String::as_str).collect();
                    format!(
                        "ticket {id} names the flow `{flow}`, which is not configured (flows: {})",
                        if known.is_empty() {
                            "none".to_string()
                        } else {
                            known.join(", ")
                        }
                    )
                })
            })
            .collect()
    }

    /// Every implementation machine: the default flow, then the extra flows by id.
    pub fn implementation_machines(&self) -> impl Iterator<Item = &SingleStateMachineConfig> {
        std::iter::once(&self.implementation).chain(self.flows.values())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SingleStateMachineConfig {
    #[serde(default)]
    pub policy: TransitionPolicy,
    #[serde(default)]
    pub states: Vec<StateDefinition>,
    /// Files this flow requires as evidence (shown in Details). Empty for ordinary flows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<EvidenceSpec>,
    /// Whether the app-only gates (the fake-backend lint, the milestone screenshot) apply to
    /// tickets of this flow. Absent: yes for the default flow, no for any other flow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_gates: Option<bool>,
}

fn default_true() -> bool {
    true
}

fn default_endpoint_provider() -> String {
    "openai_compatible".to_string()
}

fn default_tts_engine() -> String {
    "kokoro".to_string()
}

fn default_tts_voice() -> String {
    "af_heart".to_string()
}

fn default_review_output_dir() -> String {
    ".prism/reviews".to_string()
}

impl PrismConfig {
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let raw = std::fs::read_to_string(path)?;
        let mut cfg: Self = toml::from_str(&raw)?;
        cfg.apply_test_strategy_default();
        Ok(cfg)
    }

    /// Fill an implementation machine that lists no states with the default machine for
    /// `[planning].test_strategy`. Explicitly configured states are never touched.
    pub fn apply_test_strategy_default(&mut self) {
        if self.state_machines.implementation.states.is_empty() {
            let machine = StateMachine::default_implementation_for(self.planning.test_strategy);
            self.state_machines.implementation = SingleStateMachineConfig {
                policy: machine.policy,
                states: machine.states,
                ..Default::default()
            };
        }
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        let serialized = toml::to_string_pretty(self)?;
        std::fs::write(path, serialized)?;
        Ok(())
    }

    /// The effective `[permissions]`: the section when present, else the default
    /// (`project_commands`), with a legacy `claude_permission_mode = "bypassPermissions"` read
    /// as `allow_everything`.
    pub fn permissions_config(&self) -> PermissionsConfig {
        if let Some(p) = &self.permissions {
            return p.clone();
        }
        let legacy_bypass = self
            .harness
            .claude_permission_mode
            .as_deref()
            .map(str::trim)
            == Some("bypassPermissions");
        PermissionsConfig {
            mode: if legacy_bypass {
                PermissionMode::AllowEverything
            } else {
                PermissionMode::ProjectCommands
            },
            reviewers: Default::default(),
            allowed_commands: Vec::new(),
        }
    }

    /// Return the configured `[models]` section or permissive defaults.
    pub fn models_config(&self) -> ModelsConfig {
        self.models.clone().unwrap_or_default()
    }

    /// Resolve a logical tier alias (e.g., `"planning"`, `"fast"`) via `[models.aliases]`.
    pub fn resolve_model_alias(&self, model_or_alias: &str) -> String {
        self.models_config().resolve_alias(model_or_alias)
    }

    /// Collect the concrete model identifiers the project actually chose (defaults, endpoints,
    /// aliases) as an offline/fallback candidate pool. `[context_limits]` keys are limits, not
    /// choices, and are deliberately not included.
    pub fn configured_fallback_models(&self) -> Vec<String> {
        let models_cfg = self.models_config();
        let mut set = HashSet::new();

        for key in [
            &self.planning.default_model,
            &self.planning.default_execution_model,
        ] {
            let trimmed = key.trim();
            if !trimmed.is_empty() {
                set.insert(models_cfg.resolve_alias(trimmed));
            }
        }
        for role in self.roles.values() {
            if let Some(m) = role
                .model
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
            {
                set.insert(models_cfg.resolve_alias(m));
            }
        }
        for (ep_key, ep) in &models_cfg.endpoints {
            if !ep_key.trim().is_empty() {
                set.insert(ep_key.trim().to_string());
            }
            if !ep.model.trim().is_empty() {
                set.insert(ep.model.trim().to_string());
            }
        }
        for target in models_cfg.aliases.values() {
            let resolved = models_cfg.resolve_alias(target);
            if !resolved.is_empty() {
                set.insert(resolved);
            }
        }

        let mut list: Vec<String> = set.into_iter().collect();
        list.sort();
        list
    }

    /// Return the configured `[runner]` section or its defaults (a zero step cap is treated as 1;
    /// a per-dispatch budget that is not a positive number is ignored).
    pub fn runner_config(&self) -> RunnerConfig {
        let mut cfg = self.runner.clone().unwrap_or_default();
        cfg.max_steps_per_ticket = cfg.max_steps_per_ticket.max(1);
        cfg.max_budget_usd_per_dispatch = cfg
            .max_budget_usd_per_dispatch
            .filter(|b| b.is_finite() && *b > 0.0);
        // The effective cap: only a positive number limits the run (-1 and unset are unlimited;
        // other values are rejected by `validate` and `run_cap`).
        cfg.max_run_usd = cfg.max_run_usd.filter(|b| b.is_finite() && *b > 0.0);
        // With cost tracking and limits off nothing limits spending.
        if !self.budget_enabled() {
            cfg.max_run_usd = None;
            cfg.max_budget_usd_per_dispatch = None;
        }
        cfg
    }

    /// `[budget] enabled` (default `true`): false = cost tracking and limits are off.
    pub fn budget_enabled(&self) -> bool {
        self.budget.as_ref().is_none_or(|b| b.enabled)
    }

    /// The `[pricing]` section or its defaults.
    pub fn pricing_config(&self) -> PricingConfig {
        self.pricing.clone().unwrap_or_default()
    }

    /// The run spending cap as configured: unset, explicitly unlimited (`-1`) or a USD amount.
    /// `0`, other negative numbers and non-numbers are an error with a message that says what
    /// to write instead.
    pub fn run_cap(&self) -> Result<RunCap, String> {
        RunCap::from_raw(self.runner.as_ref().and_then(|r| r.max_run_usd))
    }

    /// Binary configured for `harness`: `[harnesses.<kind>].binary_path`, else `[harness].binary_path`
    /// when `harness` is the active one.
    pub fn harness_binary_path(&self, harness: &str) -> Option<String> {
        let wanted = normalize_harness_name(harness);
        let clean = |p: &Option<String>| {
            p.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        self.harnesses
            .iter()
            .find(|(name, _)| normalize_harness_name(name) == wanted)
            .and_then(|(_, o)| clean(&o.binary_path))
            .or_else(|| {
                (normalize_harness_name(&self.harness.active) == wanted)
                    .then(|| clean(&self.harness.binary_path))
                    .flatten()
            })
    }

    /// `[roles.<role>]`, when configured.
    pub fn role_config(&self, role: &str) -> Option<&RoleConfig> {
        self.roles.get(role.trim())
    }

    /// Canonical form of a pair for comparisons: harness name normalised, model alias resolved.
    pub fn canonical_pair(&self, pair: &AgentPair) -> AgentPair {
        AgentPair {
            harness: normalize_harness_name(&pair.harness),
            model: self.resolve_model_alias(&pair.model),
        }
    }

    /// The `[[fallbacks]]` row for `pair`, if any.
    pub fn fallback_rule_for(&self, pair: &AgentPair) -> Option<&FallbackTarget> {
        let wanted = self.canonical_pair(pair);
        self.fallbacks
            .iter()
            .find(|rule| {
                self.canonical_pair(&AgentPair::new(rule.harness.clone(), rule.model.clone()))
                    == wanted
            })
            .map(|rule| &rule.to)
    }

    /// Validate `[roles]`, `[[fallbacks]]` and `[runner].limit_cross_check`: known harnesses,
    /// complete pairs, no duplicate rows and no fallback cycles.
    fn validate_agents(&self, errors: &mut Vec<ConfigValidationError>) {
        let check_harness =
            |origin: String, harness: &str, errors: &mut Vec<ConfigValidationError>| {
                let name = normalize_harness_name(harness);
                if name.is_empty() {
                    errors.push(ConfigValidationError::IncompleteAgentPair { origin });
                } else if !KNOWN_HARNESSES.contains(&name.as_str()) {
                    errors.push(ConfigValidationError::UnknownHarness {
                        origin,
                        harness: harness.trim().to_string(),
                    });
                }
            };
        let check_pair =
            |origin: String, pair: &AgentPair, errors: &mut Vec<ConfigValidationError>| {
                if pair.model.trim().is_empty() {
                    errors.push(ConfigValidationError::IncompleteAgentPair {
                        origin: origin.clone(),
                    });
                }
                check_harness(origin, &pair.harness, errors);
            };

        let mut role_names: Vec<&String> = self.roles.keys().collect();
        role_names.sort();
        for name in role_names {
            let role = &self.roles[name];
            if let Some(harness) = role.harness.as_deref() {
                check_harness(format!("[roles.{name}]"), harness, errors);
            }
            if let Some(FallbackTarget::Pair(pair)) = &role.fallback {
                check_pair(format!("[roles.{name}].fallback"), pair, errors);
            }
        }
        let mut seen: HashSet<AgentPair> = HashSet::new();
        for rule in &self.fallbacks {
            let from = AgentPair::new(rule.harness.clone(), rule.model.clone());
            check_pair(
                format!("[[fallbacks]] {}/{}", rule.harness, rule.model),
                &from,
                errors,
            );
            if let FallbackTarget::Pair(to) = &rule.to {
                check_pair(
                    format!("[[fallbacks]] {}/{} `to`", rule.harness, rule.model),
                    to,
                    errors,
                );
            }
            if !seen.insert(self.canonical_pair(&from)) {
                errors.push(ConfigValidationError::DuplicateFallback {
                    harness: rule.harness.clone(),
                    model: rule.model.clone(),
                });
            }
        }
        if let Some(pair) = self
            .runner
            .as_ref()
            .and_then(|r| r.limit_cross_check.as_ref())
        {
            check_pair("[runner].limit_cross_check".to_string(), pair, errors);
        }

        // Every model a role or a fallback names must pass the [models] allow/deny policy.
        let models_cfg = self.models_config();
        let mut named: Vec<(String, String)> = Vec::new();
        let mut role_names: Vec<&String> = self.roles.keys().collect();
        role_names.sort();
        for name in role_names {
            let role = &self.roles[name];
            if let Some(model) = role.model.as_deref() {
                named.push((format!("[roles.{name}]"), model.to_string()));
            }
            if let Some(FallbackTarget::Pair(pair)) = &role.fallback {
                named.push((format!("[roles.{name}].fallback"), pair.model.clone()));
            }
        }
        for rule in &self.fallbacks {
            let origin = format!("[[fallbacks]] {}/{}", rule.harness, rule.model);
            named.push((origin.clone(), rule.model.clone()));
            if let FallbackTarget::Pair(to) = &rule.to {
                named.push((format!("{origin} `to`"), to.model.clone()));
            }
        }
        if let Some(pair) = self
            .runner
            .as_ref()
            .and_then(|r| r.limit_cross_check.as_ref())
        {
            named.push(("[runner].limit_cross_check".to_string(), pair.model.clone()));
        }
        for (origin, model) in named {
            let model = model.trim();
            if model.is_empty() {
                continue;
            }
            let reason = if models_cfg.is_explicitly_denied(model) {
                Some("it is in [models].denied")
            } else if !models_cfg.is_in_allowlist(model) {
                Some("it is not in [models].allowed")
            } else {
                None
            };
            if let Some(reason) = reason {
                errors.push(ConfigValidationError::ModelNotPermitted {
                    origin,
                    model: model.to_string(),
                    reason: reason.to_string(),
                });
            }
        }

        // Cycles: follow the table from every row; a role's own fallback is one more first hop.
        let mut starts: Vec<(Option<AgentPair>, AgentPair)> = self
            .fallbacks
            .iter()
            .map(|rule| {
                (
                    None,
                    AgentPair::new(rule.harness.clone(), rule.model.clone()),
                )
            })
            .collect();
        let mut role_names: Vec<&String> = self.roles.keys().collect();
        role_names.sort();
        for name in role_names {
            let role = &self.roles[name];
            if let (Some(model), Some(FallbackTarget::Pair(to))) = (&role.model, &role.fallback) {
                let harness = role
                    .harness
                    .clone()
                    .unwrap_or_else(|| self.harness.active.clone());
                starts.push((Some(AgentPair::new(harness, model.clone())), to.clone()));
            }
        }
        let mut reported: HashSet<String> = HashSet::new();
        for (origin, first) in starts {
            let mut chain: Vec<AgentPair> = Vec::new();
            if let Some(origin) = origin {
                chain.push(self.canonical_pair(&origin));
            }
            let mut current = self.canonical_pair(&first);
            loop {
                if chain.contains(&current) {
                    chain.push(current);
                    let text = chain
                        .iter()
                        .map(|p| format!("{}/{}", p.harness, p.model))
                        .collect::<Vec<_>>()
                        .join(" -> ");
                    let mut key: Vec<String> = chain
                        .iter()
                        .map(|p| format!("{}/{}", p.harness, p.model))
                        .collect();
                    key.sort();
                    key.dedup();
                    if reported.insert(key.join("|")) {
                        errors.push(ConfigValidationError::FallbackCycle { chain: text });
                    }
                    break;
                }
                chain.push(current.clone());
                match self.fallback_rule_for(&current) {
                    Some(FallbackTarget::Pair(next)) => current = self.canonical_pair(next),
                    _ => break,
                }
            }
        }
    }

    /// Validate `[ladders]`, `[roles.<role>].ladder` and `[escalation]` (see
    /// [`crate::escalation::validate`]). Prices come from the price cache only, never the network;
    /// without one the order of the rungs cannot be checked and is not.
    fn validate_escalation(&self, root: &Path, errors: &mut Vec<ConfigValidationError>) {
        let has_ladders = !self.ladders.is_empty()
            || self.roles.values().any(|r| r.ladder.is_some())
            || self.escalation.is_some();
        if !has_ladders {
            return;
        }
        let book = crate::pricing::PriceBook::load(
            root,
            self,
            crate::pricing::Refresh::CacheOnly,
            &crate::pricing::Env::for_user(),
        );
        let price_of = |pair: &AgentPair| {
            book.lookup(&pair.harness, &pair.model)
                .map(|found| found.price.blended())
        };
        for message in crate::escalation::validate(self, &price_of) {
            errors.push(ConfigValidationError::InvalidEscalation { message });
        }
    }

    /// The configured `[design]` section or its defaults (PRISM's guide, phone pass on).
    pub fn design_config(&self) -> DesignConfig {
        self.design.clone().unwrap_or_default()
    }

    /// The configured `[acceptance]` section or its defaults (at least one round).
    pub fn acceptance_config(&self) -> AcceptanceConfig {
        let mut cfg = self.acceptance.clone().unwrap_or_default();
        cfg.max_rounds = cfg.max_rounds.max(1);
        if cfg.release_tag_prefix.trim().is_empty() {
            cfg.release_tag_prefix = default_release_tag_prefix();
        }
        cfg
    }

    /// Return the configured `[standup_review]` section or opt-in defaults.
    pub fn standup_review_config(&self) -> StandupReviewConfig {
        self.standup_review.clone().unwrap_or_default()
    }

    /// Look up the configured context ceiling for a model or alias (falling back to endpoint
    /// `context_window`, `"default"`, or 100k).
    pub fn context_limit_for(&self, model_key: &str) -> usize {
        if let Some(&limit) = self.context_limits.get(model_key) {
            return limit;
        }
        let models_cfg = self.models_config();
        let resolved = models_cfg.resolve_alias(model_key);
        if let Some(&limit) = self.context_limits.get(&resolved) {
            return limit;
        }
        if let Some((_, ep)) = models_cfg.resolve_endpoint(model_key) {
            if let Some(window) = ep.context_window {
                return window;
            }
        }
        self.context_limits
            .get("default")
            .copied()
            .unwrap_or(100_000)
    }

    /// Programmatically validate state machine definitions and all referenced `.prism/agents/*.md` files.
    pub fn validate(
        &self,
        workspace_root: impl AsRef<Path>,
    ) -> Result<ValidationReport, Vec<ConfigValidationError>> {
        let root = workspace_root.as_ref();
        let mut errors = Vec::new();
        let mut verified_agent_specs = Vec::new();
        let mut referenced_canonical = HashSet::new();

        validate_machine(
            "planning",
            &self.state_machines.planning,
            root,
            &mut verified_agent_specs,
            &mut referenced_canonical,
            &mut errors,
        );
        validate_machine(
            "implementation",
            &self.state_machines.implementation,
            root,
            &mut verified_agent_specs,
            &mut referenced_canonical,
            &mut errors,
        );
        validate_implementation_flow(
            "implementation",
            &self.state_machines.implementation.states,
            &mut errors,
        );
        for (id, flow) in &self.state_machines.flows {
            let name = format!("flows.{id}");
            validate_machine(
                &name,
                flow,
                root,
                &mut verified_agent_specs,
                &mut referenced_canonical,
                &mut errors,
            );
            validate_implementation_flow(&name, &flow.states, &mut errors);
            for state in flow.states.iter().filter(|s| s.is_milestone_scope()) {
                errors.push(ConfigValidationError::MilestoneStateInExtraFlow {
                    machine: name.clone(),
                    state_id: state.id.clone(),
                });
            }
        }
        self.validate_agents(&mut errors);
        self.validate_escalation(root, &mut errors);
        if let Err(message) = self.run_cap() {
            errors.push(ConfigValidationError::InvalidRunCap { message });
        }
        if let Some(message) = self.design.as_ref().and_then(DesignConfig::problem) {
            errors.push(ConfigValidationError::InvalidDesign { message });
        }

        let agents_dir = root.join(".prism").join("agents");
        let mut additional_agent_files = Vec::new();
        match std::fs::read_dir(&agents_dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("md") {
                        continue;
                    }
                    let rel = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    match std::fs::read_to_string(&path) {
                        Ok(content) if !content.trim().is_empty() => {
                            let canonical = std::fs::canonicalize(&path).unwrap_or(path);
                            if !referenced_canonical.contains(&canonical) {
                                additional_agent_files.push(rel);
                            }
                        }
                        _ => errors.push(ConfigValidationError::UnreadableAgentFile { path: rel }),
                    }
                }
            }
            Err(_) => {
                errors.push(ConfigValidationError::MissingAgentsDir {
                    path: ".prism/agents".into(),
                });
            }
        }

        additional_agent_files.sort();

        if errors.is_empty() {
            Ok(ValidationReport {
                active_harness: self.harness.active.clone(),
                planning_states: self.state_machines.planning.states.len(),
                implementation_states: self.state_machines.implementation.states.len(),
                verified_agent_specs,
                additional_agent_files,
            })
        } else {
            Err(errors)
        }
    }
}

/// The constraints the runner really needs from the implementation machine, whatever its states
/// are called.
/// The problems of an implementation machine's flow (duplicate or empty IDs, a missing rework
/// target, a commands step without commands, a bad `on_fail`), as messages. Agent files are not
/// checked. Used to validate workflow templates.
pub fn flow_problems(states: &[StateDefinition]) -> Vec<String> {
    let mut errors = Vec::new();
    if states.is_empty() {
        return vec!["the implementation machine has no states".to_string()];
    }
    let mut seen = HashSet::new();
    for state in states {
        if state.id.trim().is_empty() {
            errors.push(ConfigValidationError::EmptyStateId {
                machine: "implementation".into(),
            });
        } else if !seen.insert(state.id.as_str()) {
            errors.push(ConfigValidationError::DuplicateStateId {
                machine: "implementation".into(),
                state_id: state.id.clone(),
            });
        }
    }
    validate_implementation_flow("implementation", states, &mut errors);
    errors.iter().map(|e| e.to_string()).collect()
}

fn validate_implementation_flow(
    machine: &str,
    states: &[StateDefinition],
    errors: &mut Vec<ConfigValidationError>,
) {
    if states.is_empty() {
        return;
    }
    let machine = machine.to_string();
    // Merge conflicts and merge-gate failures always need somewhere to send the ticket.
    if !states
        .iter()
        .any(|s| !s.is_milestone_scope() && s.is_rework_target())
    {
        errors.push(ConfigValidationError::MissingImplementRole {
            machine: machine.clone(),
        });
    }
    if !states.iter().any(|s| {
        !s.is_milestone_scope() && matches!(s.step_kind(), StepKind::Agent | StepKind::Commands)
    }) {
        errors.push(ConfigValidationError::NoWorkStep {
            machine: machine.clone(),
        });
    }
    for (idx, state) in states.iter().enumerate() {
        if state.is_milestone_scope() && idx + 1 != states.len() {
            errors.push(ConfigValidationError::MisplacedMilestoneState {
                machine: machine.clone(),
                state_id: state.id.clone(),
            });
        }
        if state.is_milestone_scope() {
            continue;
        }
        if state.step_kind() == StepKind::Commands
            && state.required_commands.is_empty()
            && state.required_failing_commands.is_empty()
        {
            errors.push(ConfigValidationError::EmptyCommandsStep {
                machine: machine.clone(),
                state_id: state.id.clone(),
            });
        }
        let explicit = state
            .on_fail
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());
        if let Some(target) = explicit {
            let problem = match states.iter().find(|s| s.id == target) {
                None => Some("not a state of this machine"),
                Some(_) if target == state.id => Some("the state itself"),
                Some(t) if t.is_milestone_scope() => Some("a milestone-scope state"),
                Some(_) => None,
            };
            if let Some(problem) = problem {
                errors.push(ConfigValidationError::InvalidOnFail {
                    machine: machine.clone(),
                    state_id: state.id.clone(),
                    target: target.to_string(),
                    problem: problem.to_string(),
                });
            }
        }
    }
}

fn validate_machine(
    machine_name: &str,
    machine: &SingleStateMachineConfig,
    root: &Path,
    verified_agent_specs: &mut Vec<String>,
    referenced_canonical: &mut HashSet<std::path::PathBuf>,
    errors: &mut Vec<ConfigValidationError>,
) {
    if machine.states.is_empty() {
        errors.push(ConfigValidationError::EmptyStates {
            machine: machine_name.to_string(),
        });
        return;
    }

    let mut seen_ids = HashSet::new();
    for state in &machine.states {
        if state.id.trim().is_empty() {
            errors.push(ConfigValidationError::EmptyStateId {
                machine: machine_name.to_string(),
            });
            continue;
        }
        if !seen_ids.insert(state.id.as_str()) {
            errors.push(ConfigValidationError::DuplicateStateId {
                machine: machine_name.to_string(),
                state_id: state.id.clone(),
            });
        }
        if let Some(ref spec_path) = state.agent_spec {
            let full_path = root.join(spec_path);
            if !full_path.is_file() {
                errors.push(ConfigValidationError::MissingAgentSpec {
                    machine: machine_name.to_string(),
                    state_id: state.id.clone(),
                    path: spec_path.clone(),
                });
                continue;
            }
            match std::fs::read_to_string(&full_path) {
                Ok(content) if !content.trim().is_empty() => {
                    verified_agent_specs.push(spec_path.clone());
                    let canonical = std::fs::canonicalize(&full_path).unwrap_or(full_path);
                    referenced_canonical.insert(canonical);
                }
                _ => {
                    errors.push(ConfigValidationError::InvalidAgentSpec {
                        machine: machine_name.to_string(),
                        state_id: state.id.clone(),
                        path: spec_path.clone(),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(prefix: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = crate::test_tmp::registered(format!(
            "prism-cfg-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn fallback_models_are_the_projects_choices_not_context_limit_keys() {
        let mut cfg = sample_config();
        cfg.context_limits.insert("gemini-neon".into(), 200_000);
        cfg.context_limits.insert("claude-agent/x".into(), 1);
        let models = cfg.configured_fallback_models();
        assert!(!models
            .iter()
            .any(|m| m.contains("gemini") || m.contains("agent/")));
        assert!(models.contains(&"claude-opus".to_string()));
        assert!(models.contains(&"claude-haiku".to_string()));
    }

    fn sample_config() -> PrismConfig {
        toml::from_str(
            r#"
[harness]
active = "opencode"

[planning]
default_model = "claude-opus"
default_execution_model = "claude-haiku"
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P"]
orthogonal_gantt_connectors = true

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"
agent_spec = ".prism/agents/discovery.md"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"
"#,
        )
        .unwrap()
    }

    #[test]
    fn an_old_config_with_a_nav_table_still_loads_and_saves_without_it() {
        let cfg = sample_config();
        let raw = toml::to_string_pretty(&cfg).unwrap();
        let old = format!(
            "{raw}\n[nav]\nenabled = true\nprovider = \"my-lsp {{verb}}\"\nanswer_tokens = 900\n"
        );
        let dir = temp_dir("old-nav");
        let path = dir.join("prism.config.toml");
        std::fs::write(&path, &old).unwrap();
        let loaded = PrismConfig::load_from_file(&path).expect("an old [nav] table is ignored");
        let saved = toml::to_string_pretty(&loaded).unwrap();
        assert!(!saved.contains("[nav]"), "{saved}");
    }

    #[test]
    fn design_defaults_to_prism_with_the_phone_pass_and_parses_every_form() {
        let cfg = sample_config();
        assert!(cfg.design.is_none());
        let design = cfg.design_config();
        assert_eq!(design.system, "prism");
        assert!(design.phone);
        let raw = toml::to_string_pretty(&cfg).unwrap();
        assert!(!raw.contains("[design]"), "an absent section stays absent");
        for (text, system, phone) in [
            ("[design]\nsystem = \"none\"\n", "none", true),
            (
                "[design]\nsystem = \"docs/design-system.md\"\nphone = false\n",
                "docs/design-system.md",
                false,
            ),
            ("[design]\nphone = false\n", "prism", false),
        ] {
            let with: PrismConfig = toml::from_str(&format!("{raw}\n{text}")).unwrap();
            let design = with.design_config();
            assert_eq!((design.system.as_str(), design.phone), (system, phone));
            assert_eq!(design.problem(), None);
        }
    }

    #[test]
    fn a_design_path_must_be_a_relative_markdown_file_inside_the_project() {
        let bad = |system: &str| {
            DesignConfig {
                system: system.into(),
                phone: true,
            }
            .problem()
        };
        assert!(bad("../x.md").is_some());
        assert!(bad("docs/../../x.md").is_some());
        assert!(bad("/etc/guide.md").is_some());
        assert!(bad("docs/design.txt").is_some());
        assert!(bad("").is_some());
        assert!(bad("docs/design.md").is_none());
        let dir = temp_dir("design-bad");
        let agents = dir.join(".prism/agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(agents.join("discovery.md"), "# D\n").unwrap();
        std::fs::write(agents.join("implementer.md"), "# I\n").unwrap();
        let mut cfg = sample_config();
        cfg.design = Some(DesignConfig {
            system: "../x.md".into(),
            phone: true,
        });
        let errs = cfg.validate(&dir).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| matches!(e, ConfigValidationError::InvalidDesign { .. })));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_old_config_with_the_legacy_profile_key_still_parses_and_a_new_one_omits_it() {
        let cfg = sample_config();
        assert_eq!(cfg.planning.ui_default_profile, "facet-mui-vscode-dense");
        let mut without = cfg.clone();
        without.planning.ui_default_profile = String::new();
        let raw = toml::to_string_pretty(&without).unwrap();
        assert!(!raw.contains("ui_default_profile"));
        let back: PrismConfig = toml::from_str(&raw).unwrap();
        assert!(back.planning.ui_default_profile.is_empty());
    }

    #[test]
    fn validate_passes_with_present_non_empty_specs() {
        let dir = temp_dir("valid");
        let agents = dir.join(".prism/agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(agents.join("discovery.md"), "# Discovery\n").unwrap();
        std::fs::write(agents.join("implementer.md"), "# Implementer\n").unwrap();
        std::fs::write(agents.join("extra.md"), "# Extra\n").unwrap();

        let report = sample_config().validate(&dir).unwrap();
        assert_eq!(report.active_harness, "opencode");
        assert_eq!(report.planning_states, 1);
        assert_eq!(report.implementation_states, 1);
        assert_eq!(report.verified_agent_specs.len(), 2);
        assert_eq!(
            report.additional_agent_files,
            vec![".prism/agents/extra.md".to_string()]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_reports_missing_and_empty_specs_and_duplicate_ids() {
        let dir = temp_dir("invalid");
        let agents = dir.join(".prism/agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(agents.join("discovery.md"), "   \n").unwrap();

        let mut cfg = sample_config();
        cfg.state_machines.planning.states.push(StateDefinition {
            id: "discovery".into(),
            label: "Duplicate".into(),
            ..StateDefinition::default()
        });

        let errs = cfg.validate(&dir).unwrap_err();
        assert!(errs.contains(&ConfigValidationError::DuplicateStateId {
            machine: "planning".into(),
            state_id: "discovery".into(),
        }));
        assert!(errs.contains(&ConfigValidationError::InvalidAgentSpec {
            machine: "planning".into(),
            state_id: "discovery".into(),
            path: ".prism/agents/discovery.md".into(),
        }));
        assert!(errs.contains(&ConfigValidationError::MissingAgentSpec {
            machine: "implementation".into(),
            state_id: "make_it_green".into(),
            path: ".prism/agents/implementer.md".into(),
        }));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn standup_review_defaults_when_omitted_and_parses_when_present() {
        let cfg = sample_config();
        assert!(cfg.standup_review.is_none());
        let defaults = cfg.standup_review_config();
        assert!(!defaults.enabled);
        assert_eq!(defaults.tts_engine, "kokoro");
        assert_eq!(defaults.output_dir, ".prism/reviews");
        assert!(defaults.require_all_milestone_slices);

        let dir = temp_dir("standup-roundtrip");
        let cfg_path = dir.join("prism.config.toml");
        let mut updated = cfg;
        updated.standup_review = Some(StandupReviewConfig {
            enabled: true,
            tts_engine: "mock".into(),
            tts_voice: "af_bella".into(),
            output_dir: ".prism/custom-reviews".into(),
            require_all_milestone_slices: true,
        });
        updated.save_to_file(&cfg_path).unwrap();

        let reloaded = PrismConfig::load_from_file(&cfg_path).unwrap();
        let review = reloaded.standup_review.expect("standup_review section");
        assert!(review.enabled);
        assert_eq!(review.tts_engine, "mock");
        assert_eq!(review.tts_voice, "af_bella");
        assert_eq!(review.output_dir, ".prism/custom-reviews");
        assert!(review.require_all_milestone_slices);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_reports_implementation_machine_without_implement_role() {
        let dir = temp_dir("no-implement-role");
        let agents = dir.join(".prism/agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(agents.join("discovery.md"), "# Discovery\n").unwrap();
        std::fs::write(agents.join("implementer.md"), "# Implementer\n").unwrap();

        let mut cfg = sample_config();
        cfg.state_machines.implementation.states[0].id = "build".into();
        let errs = cfg.validate(&dir).unwrap_err();
        assert!(errs.contains(&ConfigValidationError::MissingImplementRole {
            machine: "implementation".into(),
        }));

        // An explicit role on a custom ID satisfies the check.
        cfg.state_machines.implementation.states[0].role =
            Some(crate::state_machine::StateRole::Implement);
        cfg.validate(&dir)
            .expect("explicit implement role validates");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn runner_and_permission_mode_sections_default_and_parse() {
        let cfg = sample_config();
        assert!(cfg.runner.is_none());
        assert_eq!(cfg.runner_config().max_steps_per_ticket, 16);
        assert_eq!(cfg.runner_config().backoff_secs, vec![30, 120, 480]);
        assert!(cfg.harness.claude_permission_mode.is_none());

        let raw = toml::to_string_pretty(&cfg).unwrap();
        let with_sections = format!(
            "{}\n[runner]\nmax_steps_per_ticket = 5\nbackoff_secs = [1, 2]\n",
            raw.replace(
                "active = \"opencode\"",
                "active = \"opencode\"\nclaude_permission_mode = \"bypassPermissions\""
            )
        );
        let parsed: PrismConfig = toml::from_str(&with_sections).unwrap();
        assert_eq!(parsed.runner_config().max_steps_per_ticket, 5);
        assert_eq!(parsed.runner_config().backoff_secs, vec![1, 2]);
        assert_eq!(
            parsed.harness.claude_permission_mode.as_deref(),
            Some("bypassPermissions")
        );
    }
}
