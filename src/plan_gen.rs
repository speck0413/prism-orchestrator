//! Project plan generation: from a plain-language brief to a specification, a ticket DAG, gate
//! and launch commands, and an unattended-ready workspace.
//!
//! Generation is hierarchical so it scales past one model response:
//!
//! 1. **Outline** (one planner call): the specification, the stack the planner chose (with its
//!    justification), the gate and launch commands for that stack, the architectural layers, the
//!    milestones and an outline of capability areas ("epics").
//! 2. **Decomposition** (one planner call per epic, bounded parallelism): each epic becomes thin
//!    slices sized for a small model.
//! 3. **Merge** (Rust): globally unique ticket IDs, cross-epic dependencies resolved by epic
//!    reference, full DAG validation and a deterministic lint.
//!
//! Nothing here is specific to a kind of project or a technology, and no slice count is fixed:
//! the planner sizes the outline from the brief and Rust only enforces the per-slice budget.

use crate::agents::{
    capture_usage_limit, choose_agent, probe_delay_secs, probe_pair, usage_limit_from_error,
    AgentChoice, HarnessRegistry, ResolvedAgent, SingleAdapterRegistry, PHASE_USAGE_PROBE,
};
use crate::config::AgentPair;
use crate::config::{PrismConfig, RunnerConfig, SingleStateMachineConfig};
use crate::dag::{
    Assignee, Conventions, DagError, ModelAssignment, PlanStats, Prerequisite, ReleaseMilestone,
    ScaffoldChoice, Ticket, TicketDag, TicketKind, TicketStatus,
};
use crate::harness::{HarnessAdapter, HarnessInvocation, TokenUsage};
use crate::launcher::{LaunchConfig, LAUNCH_CONFIG_REL_PATH};
use crate::prompts::Data as PromptData;
use crate::runner::{
    active_run_pid, init_run_state_from_workspace, load_run_state, planner_agent,
    record_planner_usage_on, save_run_state,
};
use crate::state_machine::{StateMachine, StateRole, TestStrategy};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use thiserror::Error;

mod increment_stages;
pub(crate) use increment_stages::plan_increment_scoped;

/// Most acceptance criteria one slice may carry.
pub const MAX_ACCEPTANCE_CRITERIA: usize = 3;

/// Most slices one milestone may hold before the lint reports it.
pub const MAX_SLICES_PER_MILESTONE: usize = 12;

/// Epic decomposition calls that run at the same time unless the caller says otherwise.
pub const DEFAULT_PLAN_PARALLELISM: usize = 4;

/// Characters of the specification repeated in every epic prompt.
const SPEC_EXCERPT_CHARS: usize = 16_000;

/// Claude Code permission mode for fully unattended runs.
pub const PERMISSION_MODE_UNATTENDED: &str = "bypassPermissions";

/// Claude Code permission mode when the user did not allow unattended commands (legacy spelling
/// of `[permissions].mode = "project_commands"`).
pub const PERMISSION_MODE_EDITS_ONLY: &str = "acceptEdits";

/// What the user told the wizard (or `prism plan generate`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRequest {
    pub project_name: String,
    /// Who the product is for and the problem it solves.
    pub target_user: String,
    /// What it must do.
    pub core_workflows: String,
    /// Constraints and non-goals.
    pub constraints: String,
    /// Harness that plans (e.g. `claude`), chosen in the wizard. Empty uses the open project's
    /// own harness setting.
    #[serde(default)]
    pub harness: String,
    /// Model (ID or alias) that plans. Empty uses the `planning` role model.
    #[serde(default)]
    pub planning_model: String,
    /// Model (ID or alias) assigned to the slices. Empty uses the `fast` alias, then
    /// `[planning].default_execution_model`.
    #[serde(default)]
    pub execution_model: String,
    #[serde(default)]
    pub discovery_summary: Option<String>,
    /// Vague answers the person replaced with sharper ones (the original is kept in the plan's
    /// spec record).
    #[serde(default)]
    pub clarifications: Vec<crate::decisions::Clarification>,
    /// An existing project folder to plan changes for (`prism import`): it is scanned for the
    /// project dossier, no scaffold is used and only the requested changes are sliced.
    #[serde(default)]
    pub import_root: Option<String>,
    /// With `import_root`: read only these repo-relative folders or globs (empty = everything).
    #[serde(default)]
    pub import_paths: Vec<String>,
    /// With `import_root`: plan for this scope (`.prism/scopes/<id>.toml` of the folder): the scan
    /// reads the scope's folders and the plan's tickets carry the scope.
    #[serde(default)]
    pub import_scope: Option<String>,
}

/// Progress of a plan generation, reported to the caller as it happens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum PlanProgress {
    /// The outline call was dispatched.
    OutlineStarted { model: String },
    /// The outline is in: how much work there is.
    OutlineReady { epics: usize, milestones: usize },
    /// One epic is being decomposed (`index` counts from 1).
    EpicStarted {
        index: usize,
        total: usize,
        epic_id: String,
        title: String,
    },
    /// A planner call failed or returned unusable output and is tried once more.
    Retry { subject: String, reason: String },
    /// The lint found problems and the planner is asked once to repair them.
    Repair { subject: String, findings: usize },
    /// One epic is decomposed (`completed` of `total` are done so far).
    EpicDone {
        completed: usize,
        total: usize,
        epic_id: String,
        slices: usize,
    },
    /// A stage result kept from an earlier attempt was reused.
    Resumed { what: String },
    /// Every usable pair is out of usage; generation waits and continues by itself.
    WaitingForUsage {
        harness: String,
        model: String,
        until_epoch_secs: u64,
    },
    /// Everything is merged and validated.
    Merged {
        slices: usize,
        milestones: usize,
        warnings: usize,
    },
}

impl PlanProgress {
    /// One plain sentence for a progress line.
    pub fn describe(&self) -> String {
        match self {
            PlanProgress::OutlineStarted { model } => {
                format!("Writing the specification and outline with {model}")
            }
            PlanProgress::OutlineReady { epics, milestones } => {
                format!("Outline ready: {epics} capability area(s) in {milestones} milestone(s)")
            }
            PlanProgress::EpicStarted {
                index,
                total,
                title,
                ..
            } => format!("Outline ready, decomposing area {index} of {total}: {title}"),
            PlanProgress::Retry { subject, reason } => {
                format!("Trying {subject} once more: {reason}")
            }
            PlanProgress::Repair { subject, findings } => {
                format!("Asking the planner to fix {findings} problem(s) in {subject}")
            }
            PlanProgress::EpicDone {
                completed,
                total,
                slices,
                ..
            } => format!("Decomposed {completed} of {total} areas (+{slices} slices)"),
            PlanProgress::Resumed { what } => {
                format!("Kept from the earlier attempt: {what}")
            }
            PlanProgress::WaitingForUsage {
                harness,
                model,
                until_epoch_secs,
            } => format!(
                "Waiting for usage: {harness} / {model} is out of usage; checking again at {}",
                crate::runner::format_epoch_utc(*until_epoch_secs)
            ),
            PlanProgress::Merged {
                slices,
                milestones,
                warnings,
            } => format!(
                "Plan merged: {slices} slice(s) in {milestones} milestone(s), {warnings} warning(s)"
            ),
        }
    }
}

/// One deterministic lint finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintFinding {
    /// `too_many_acceptance_criteria` | `no_acceptance_criteria` | `no_owned_paths` |
    /// `overlapping_owned_paths` | `milestone_too_large` | `missing_gate_commands` |
    /// `missing_launch_commands` | `missing_stack_justification` | `unknown_dependency` |
    /// `dependency_cycle` | `unknown_layer` | `unknown_output_layer` | `single_layer` | `not_vertical` (a preference) | `unknown_milestone` | `no_slices` |
    /// `repair_rejected` | `shared_file_not_owned` | `shared_file_unordered`
    pub code: String,
    /// A ticket ID, epic ID, milestone ID, or `plan`.
    pub subject: String,
    pub message: String,
}

/// The wording of a lint finding: `plan/lint-messages.md`, by code.
fn lint_text(key: &str, pairs: &[(&str, String)]) -> String {
    crate::prompts::phrase_scoped("plan/lint-messages", key, pairs)
}

impl LintFinding {
    fn new(code: &str, subject: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            subject: subject.into(),
            message: message.into(),
        }
    }
}

/// Token usage of one planner call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanningCall {
    /// `outline`, `epic:<id>`, `merge`, with a `(repair)` suffix on repair calls.
    pub label: String,
    pub model: String,
    pub usage: TokenUsage,
}

/// One capability area of the outline and the tickets it became.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpicSummary {
    pub id: String,
    pub title: String,
    pub scope: String,
    pub milestone_id: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub ticket_ids: Vec<String>,
}

/// A generated plan, ready to be reviewed and written with [`write_project_workspace`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedPlan {
    /// Model that planned.
    pub model: String,
    pub harness: String,
    pub summary: String,
    /// The specification (Markdown), including the stack and why it was chosen.
    pub prd_markdown: String,
    /// The stack the planner chose, in one line.
    #[serde(default)]
    pub stack: String,
    #[serde(default)]
    pub stack_justification: String,
    pub dag: TicketDag,
    /// Gate commands for the chosen stack (the QA state's `required_commands`).
    #[serde(default)]
    pub qa_required_commands: Vec<String>,
    #[serde(default)]
    pub launch_config: Option<LaunchConfig>,
    #[serde(default)]
    pub epics: Vec<EpicSummary>,
    /// Lint findings that are still true after the automatic repair round.
    #[serde(default)]
    pub warnings: Vec<LintFinding>,
    /// Token usage of every planner call that produced this plan.
    #[serde(default)]
    pub planning_calls: Vec<PlanningCall>,
    /// What prepares a fresh checkout (also in `dag.setup_commands`).
    #[serde(default)]
    pub setup_commands: Vec<String>,
    /// Tools that must already be installed (also in `dag.prerequisites`).
    #[serde(default)]
    pub prerequisites: Vec<Prerequisite>,
    #[serde(default)]
    pub conventions: Conventions,
    /// Slice counts by kind and how wide the plan can run.
    #[serde(default)]
    pub stats: Option<PlanStats>,
    /// The scaffold the plan starts from (also in `dag.scaffold`).
    #[serde(default)]
    pub scaffold: Option<ScaffoldChoice>,
    /// What the build is expected to cost and the spending cap proposed for it (a person
    /// approves it; see `budget`).
    #[serde(default)]
    pub budget: Option<crate::budget::BudgetProposal>,
    /// The deterministic estimate behind the proposal.
    #[serde(default)]
    pub budget_estimate: Option<crate::budget::BaselineEstimate>,
    /// Checks and edge-case questions the planner proposes for the person to look at (empty when
    /// the model left them out). Answers are applied with [`apply_plan_decisions_with`].
    #[serde(default)]
    pub proposals: crate::decisions::Proposals,
    /// What the person confirmed so far (written to `.prism/spec-record.json`).
    #[serde(default)]
    pub spec_record: crate::decisions::SpecRecord,
}

#[derive(Debug, Error)]
pub enum PlanGenError {
    #[error("the project brief is empty: describe what the product must do")]
    EmptyBrief,
    #[error("planning the outline failed twice: {0}")]
    Outline(String),
    #[error("{} capability area(s) could not be planned after one retry each: {}", .0.len(), .0.join("; "))]
    Epics(Vec<String>),
    #[error("the merged plan is not a valid ticket DAG: {0}")]
    Dag(#[from] DagError),
    #[error(
        "a PRISM run is active in this workspace (pid {0}); stop it before writing a new plan"
    )]
    RunActive(u32),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
    #[error("planning was cancelled; nothing was written")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

fn io_err(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> PlanGenError {
    let context = context.into();
    move |source| PlanGenError::Io { context, source }
}

// ---------------------------------------------------------------------------------------------
// Planner wire formats
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct OutlineMilestone {
    id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    label: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct OutlineEpic {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    milestone_id: String,
    #[serde(default)]
    depends_on: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct Outline {
    #[serde(default, alias = "prd_markdown")]
    spec_markdown: String,
    #[serde(default)]
    stack: String,
    #[serde(default)]
    stack_justification: String,
    #[serde(default)]
    project_id: String,
    /// What the product is and who it is for, in at most two sentences.
    #[serde(default)]
    project_summary: String,
    #[serde(default)]
    domain_profile: String,
    #[serde(default)]
    architectural_layers: Vec<String>,
    #[serde(default)]
    output_layers: Vec<String>,
    #[serde(default)]
    gate_commands: Vec<String>,
    /// The layout every capability area follows.
    #[serde(default)]
    conventions: Conventions,
    #[serde(default)]
    setup_commands: Vec<String>,
    #[serde(default)]
    prerequisites: Vec<Prerequisite>,
    /// `.gitignore` patterns for the stack's build output, caches and bytecode.
    #[serde(default)]
    ignore_patterns: Vec<String>,
    #[serde(default)]
    launch_config: Option<LaunchConfig>,
    #[serde(default)]
    milestones: Vec<OutlineMilestone>,
    #[serde(default)]
    epics: Vec<OutlineEpic>,
    /// Checks the planner proposes the person confirms (read leniently by `Proposals`).
    #[serde(default)]
    verification_checks: serde_json::Value,
    /// "What should happen when...?" questions the planner proposes.
    #[serde(default)]
    edge_case_questions: serde_json::Value,
    /// The scaffold the planner picked (or `none` with a reason).
    #[serde(default, deserialize_with = "deserialize_scaffold")]
    scaffold: Option<OutlineScaffold>,
    /// The planner's choice after validation, with every parameter resolved (set by Rust).
    #[serde(default)]
    scaffold_choice: Option<ScaffoldChoice>,
    /// The plan is for an existing project (set by Rust, never read from the reply).
    #[serde(skip)]
    import: bool,
}

/// The planner's scaffold pick: an id (or `none`), why, the parameter values and a justification
/// for every convention it set differently from the scaffold's.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct OutlineScaffold {
    #[serde(default)]
    id: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    parameters: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    overrides: BTreeMap<String, String>,
}

/// `"scaffold": {...}` or just `"scaffold": "<id>"`; anything else is no choice.
fn deserialize_scaffold<'de, D>(d: D) -> Result<Option<OutlineScaffold>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(d)?;
    Ok(match value {
        serde_json::Value::String(id) => Some(OutlineScaffold {
            id,
            ..Default::default()
        }),
        serde_json::Value::Object(_) => serde_json::from_value(value).ok(),
        _ => None,
    })
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct SliceSpec {
    #[serde(default)]
    key: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    acceptance_criteria: Vec<String>,
    #[serde(default)]
    owned_paths: Vec<String>,
    /// Why the slice touches no files (the only excuse for empty `owned_paths`).
    #[serde(default)]
    no_owned_paths_reason: Option<String>,
    #[serde(default)]
    layers_impacted: Vec<String>,
    /// Keys of slices in the same epic, or `epic:<id>` for another capability area.
    #[serde(default)]
    depends_on: Vec<String>,
    /// Checks this slice owns (optional; for every slice or for none).
    #[serde(default)]
    gate_commands: Vec<String>,
    /// Optional prompt pieces for this slice's agents (`setup`, `pack:<id>`).
    #[serde(default)]
    prompt_flags: Vec<String>,
    /// Prerequisite names this slice cannot be built without.
    #[serde(default)]
    requires: Vec<String>,
    /// `skeleton` | `component` | `integration` | `vertical` (the default).
    #[serde(default)]
    kind: String,
    /// The flow (state machine) this slice runs; omitted for the default flow. The file globs of
    /// the domain rules decide in the end.
    #[serde(default)]
    flow: Option<String>,
    /// For an integration slice: keys of the component slices of this area it wires in, or
    /// `epic:<id>` for all components of another area.
    #[serde(default)]
    integrates: Vec<String>,
}

impl SliceSpec {
    fn ticket_kind(&self) -> TicketKind {
        TicketKind::from_word(&self.kind)
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct EpicSlices {
    #[serde(default)]
    slices: Vec<SliceSpec>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct MergePatchDependency {
    ticket: String,
    depends_on: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct MergePatchMilestone {
    id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    tickets: Vec<String>,
}

/// Restructuring of one slice by the merge repair: each field present replaces the slice's own.
#[derive(Debug, Clone, Default, Deserialize)]
struct MergePatchSlice {
    ticket: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    owned_paths: Option<Vec<String>>,
    #[serde(default)]
    depends_on: Option<Vec<String>>,
    #[serde(default)]
    integrates: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct MergePatch {
    #[serde(default)]
    slices: Vec<MergePatchSlice>,
    #[serde(default)]
    add_dependencies: Vec<MergePatchDependency>,
    #[serde(default)]
    milestones: Vec<MergePatchMilestone>,
}

fn clean(items: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect()
}

/// Last JSON object in `text` that has `key` (planner replies wrap the JSON in prose and fences,
/// and end with a signal object).
fn extract_json_with_key(text: &str, key: &str) -> Option<serde_json::Value> {
    let mut best = None;
    let mut skip_until = 0usize;
    for (idx, byte) in text.bytes().enumerate() {
        if byte != b'{' || idx < skip_until {
            continue;
        }
        let mut stream =
            serde_json::Deserializer::from_str(&text[idx..]).into_iter::<serde_json::Value>();
        if let Some(Ok(value)) = stream.next() {
            if value.get(key).is_some() {
                // Objects nested inside this one are not candidates.
                skip_until = idx + stream.byte_offset();
                best = Some(value);
            }
        }
    }
    best
}

// ---------------------------------------------------------------------------------------------
// Prompts
// ---------------------------------------------------------------------------------------------

/// What every plan prompt is rendered against: the workspace whose templates and planner
/// markdown are read from disk.
#[derive(Debug, Clone)]
pub struct PromptSource {
    pub root: PathBuf,
    /// The workspace's planner markdown (see [`crate::runner::planner_guidance`]).
    pub guidance: String,
    /// The slice planner's markdown alone, for the capability-area prompts (see
    /// [`crate::runner::slice_planner_guidance`]).
    pub slice_guidance: String,
    /// The dossier of the folder being imported (`None` for a new project).
    pub import: Option<crate::import::Dossier>,
    /// The UI guide the plan prompts cite (see [`crate::design`]).
    pub design: crate::design::DesignContext,
}

impl PromptSource {
    pub fn load(root: &Path, config: &PrismConfig) -> Self {
        Self {
            root: root.to_path_buf(),
            guidance: with_domain_extra(
                crate::runner::planner_guidance(root, config),
                root,
                config,
            ),
            slice_guidance: with_domain_extra(
                crate::runner::slice_planner_guidance(root, config),
                root,
                config,
            ),
            import: None,
            design: crate::design::context_for_planning(&config.design_config(), root),
        }
    }
}

/// Planner guidance followed by the active domain packs' planner fragments, when there are any.
fn with_domain_extra(base: String, root: &Path, config: &PrismConfig) -> String {
    let extra = crate::domains::planner_extra(root, config);
    if extra.is_empty() {
        base
    } else if base.is_empty() {
        extra
    } else {
        format!("{base}\n\n{extra}")
    }
}

/// The import values of a plan prompt: the `import` flags (always set, so a template can test
/// them) and the dossier text, cut to `doc_chars` per documentation file.
fn import_data(
    data: PromptData,
    source: &PromptSource,
    doc_chars: usize,
    max_docs: usize,
) -> PromptData {
    match &source.import {
        None => crate::import::ScopeFacts::prompt_data(
            data.flag("import", false)
                .flag("import_needs_harness", false)
                .set("import_dossier", ""),
            None,
        ),
        Some(dossier) => crate::import::ScopeFacts::prompt_data(
            data.flag("import", true)
                .flag("import_needs_harness", dossier.needs_e2e_harness)
                .set(
                    "import_dossier",
                    dossier.markdown(&source.root, doc_chars, max_docs),
                ),
            dossier.scope.as_ref(),
        ),
    }
}

fn brief_data(req: &PlanRequest) -> PromptData {
    PromptData::new()
        .set("project_name", req.project_name.trim())
        .set("target_user", req.target_user.trim())
        .set("core_workflows", req.core_workflows.trim())
        .set("constraints", req.constraints.trim())
        .opt("discovery", req.discovery_summary.as_deref().map(str::trim))
}

fn finding_rows(findings: &[LintFinding]) -> Vec<crate::prompts::Row> {
    findings
        .iter()
        .map(|f| {
            crate::prompts::row([
                ("code", f.code.clone()),
                ("subject", f.subject.clone()),
                ("message", f.message.clone()),
            ])
        })
        .collect()
}

fn conventions_data(data: PromptData, conv: &Conventions) -> PromptData {
    data.set("conv.source_roots", conv.source_roots.join(", "))
        .set("conv.module_naming", conv.module_naming.trim())
        .set("conv.test_location", conv.test_location.trim())
        .set("conv.test_naming", conv.test_naming.trim())
        .set("conv.entry_points", conv.entry_points.join(", "))
        .set("conv.shared_files", conv.shared_files.join(", "))
}

/// Stage 1 prompt (`plan/outline.md`): specification, stack, conventions, commands, layers,
/// milestones and the outline of capability areas. `repair` adds the lint findings and the
/// previous answer.
pub fn render_outline_prompt(
    source: &PromptSource,
    req: &PlanRequest,
    repair: Option<(&[LintFinding], &str)>,
) -> String {
    let (findings, previous) = repair.unwrap_or((&[], ""));
    let registry = crate::scaffold::registry(&source.root);
    let data = import_data(brief_data(req), source, 3_000, 8)
        .set("planner_guidance", source.guidance.clone())
        .rows("scaffolds", crate::scaffold::prompt_rows(&registry))
        .flag("has_scaffolds", !registry.scaffolds.is_empty())
        .rows("findings", finding_rows(findings))
        .set("previous_json", previous);
    let data = source.design.apply_reporting(&source.root, data);
    crate::prompts::render(&source.root, "plan/outline", &data)
}

/// Stage 2 prompt (`plan/area.md`): decompose one capability area into slices.
fn render_epic_prompt(
    source: &PromptSource,
    req: &PlanRequest,
    outline: &Outline,
    epic_index: usize,
    repair: Option<(&[LintFinding], &str)>,
) -> String {
    let epic = &outline.epics[epic_index];
    let spec = outline.spec_markdown.trim();
    let truncated = spec.chars().count() > SPEC_EXCERPT_CHARS;
    let (findings, previous) = repair.unwrap_or((&[], ""));
    let areas = outline
        .epics
        .iter()
        .enumerate()
        .map(|(idx, other)| {
            crate::prompts::row([
                ("id", other.id.clone()),
                (
                    "yours",
                    if idx == epic_index { "true" } else { "" }.to_string(),
                ),
                ("milestone", other.milestone_id.clone()),
                ("title", other.title.trim().to_string()),
            ])
        })
        .collect();
    let data = conventions_data(
        import_data(brief_data(req), source, 600, 4),
        &outline.conventions,
    )
    .set(
        "project.summary",
        if outline.project_summary.trim().is_empty() {
            req.project_name.trim()
        } else {
            outline.project_summary.trim()
        },
    )
    .set("stack", outline.stack.trim())
    .set("domain_profile", outline.domain_profile.clone())
    .set("layers", outline.architectural_layers.join(" | "))
    .set("output_layers", outline.output_layers.join(" | "))
    .set(
        "gate_commands",
        outline
            .gate_commands
            .iter()
            .map(|c| format!("`{c}`"))
            .collect::<Vec<_>>()
            .join(", "),
    )
    .set(
        "prerequisites",
        outline
            .prerequisites
            .iter()
            .map(|p| p.name.trim().to_string())
            .collect::<Vec<_>>()
            .join(", "),
    )
    .set(
        "spec",
        spec.chars().take(SPEC_EXCERPT_CHARS).collect::<String>(),
    )
    .flag("spec_truncated", truncated)
    .rows("areas", areas)
    .set("area.id", epic.id.clone())
    .set("area.title", epic.title.trim())
    .set("area.scope", epic.scope.trim())
    .set("area.depends_on", epic.depends_on.join(", "))
    .flag("is_first", epic_index == 0)
    .set(
        "scaffold_id",
        scaffold_value(source, outline, |_, s| s.spec.id.clone()),
    )
    .set(
        "scaffold_name",
        scaffold_value(source, outline, |_, s| s.spec.name.clone()),
    )
    .set(
        "scaffold_guide",
        scaffold_value(source, outline, rendered_guide),
    )
    .set(
        "scaffold_tests",
        scaffold_value(source, outline, rendered_tests),
    )
    .set(
        "scaffold_registration",
        scaffold_value(source, outline, |o, _| {
            o.conventions.registration_points.join(", ")
        }),
    )
    .set("planner_guidance", source.slice_guidance.clone())
    .rows("findings", finding_rows(findings))
    .set("previous_json", previous);
    let design = source
        .design
        .for_profile(&outline.domain_profile)
        .with_planned_guide(&outline.conventions.ui_guide);
    let data = design.apply(data);
    crate::prompts::render(&source.root, "plan/area", &data)
}

/// Merge-repair prompt (`plan/merge-repair.md`): problems that only exist once all capability
/// areas are merged.
fn render_merge_repair_prompt(
    source: &PromptSource,
    dag: &TicketDag,
    epics: &[EpicSummary],
    findings: &[LintFinding],
) -> String {
    let epic_of: HashMap<&str, &str> = epics
        .iter()
        .flat_map(|e| {
            e.ticket_ids
                .iter()
                .map(move |t| (t.as_str(), e.id.as_str()))
        })
        .collect();
    let dash = |items: &[String]| {
        if items.is_empty() {
            "-".to_string()
        } else {
            items.join(", ")
        }
    };
    let data = PromptData::new()
        .rows("findings", finding_rows(findings))
        .rows(
            "milestones",
            dag.milestones
                .iter()
                .map(|m| {
                    crate::prompts::row([
                        ("id", m.id.clone()),
                        ("version", m.version.clone()),
                        ("label", m.label.clone()),
                        ("count", m.required_tickets.len().to_string()),
                    ])
                })
                .collect(),
        )
        .rows(
            "slices",
            dag.tickets
                .iter()
                .map(|t| {
                    crate::prompts::row([
                        ("id", t.id.clone()),
                        ("kind", t.kind.as_str().to_string()),
                        (
                            "area",
                            epic_of
                                .get(t.id.as_str())
                                .copied()
                                .unwrap_or("?")
                                .to_string(),
                        ),
                        (
                            "milestone",
                            t.milestone_id.clone().unwrap_or_else(|| "-".to_string()),
                        ),
                        ("title", t.title.clone()),
                        ("owns", dash(&t.owned_paths)),
                        ("depends_on", dash(&t.depends_on)),
                    ])
                })
                .collect(),
        )
        .set("max_slices", MAX_SLICES_PER_MILESTONE.to_string());
    crate::prompts::render(&source.root, "plan/merge-repair", &data)
}

/// Budget prompt (`plan/budget.md`): the plan priced mechanically, for the planner to judge.
fn render_budget_prompt(
    source: &PromptSource,
    dag: &TicketDag,
    outline: &Outline,
    estimate: &crate::budget::BaselineEstimate,
    warnings: &[LintFinding],
) -> String {
    let data = PromptData::new()
        .set("project_name", dag.project_name.trim())
        .set("project_summary", outline.project_summary.trim())
        .set("slices", dag.tickets.len().to_string())
        .flag("has_history", estimate.source == "history")
        .set("history_tickets", estimate.history_tickets.to_string())
        .rows(
            "lines",
            estimate
                .lines
                .iter()
                .map(|l| {
                    crate::prompts::row([
                        ("item", l.item.clone()),
                        ("count", l.count.to_string()),
                        ("price", format!("{:.2}", l.each_usd)),
                        ("usd", format!("{:.2}", l.usd)),
                    ])
                })
                .collect(),
        )
        .set("baseline_total", format!("{:.2}", estimate.total_usd))
        .set("baseline_low", format!("{:.2}", estimate.low_usd))
        .set("baseline_high", format!("{:.2}", estimate.high_usd))
        .set("baseline_confidence", format!("{:.2}", estimate.confidence))
        .flag("has_price_basis", estimate.price_basis.is_some())
        .set(
            "price_basis",
            estimate.price_basis.clone().unwrap_or_default(),
        )
        .set("stack", outline.stack.trim())
        .set(
            "warnings",
            if warnings.is_empty() {
                "none".to_string()
            } else {
                warnings
                    .iter()
                    .map(|w| w.code.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            },
        );
    crate::prompts::render(&source.root, "plan/budget", &data)
}

// ---------------------------------------------------------------------------------------------
// Lint
// ---------------------------------------------------------------------------------------------

fn normalize_path(path: &str) -> String {
    let mut p = path.trim().replace('\\', "/");
    while let Some(rest) = p.strip_prefix("./") {
        p = rest.to_string();
    }
    while p.len() > 1 && p.ends_with('/') {
        p.pop();
    }
    // A glob owns everything under its fixed prefix.
    if let Some(star) = p.find('*') {
        p.truncate(star);
        while p.ends_with('/') {
            p.pop();
        }
    }
    p
}

/// True when two owned paths are the same file or one contains the other.
/// True when `path` is `root` or lies under it (`.` is the project's top level: everything).
pub fn path_under(root: &str, path: &str) -> bool {
    let (root, path) = (normalize_path(root), normalize_path(path));
    root.is_empty() || root == "." || path == root || path.starts_with(&format!("{root}/"))
}

pub fn paths_overlap(a: &str, b: &str) -> bool {
    let (a, b) = (normalize_path(a), normalize_path(b));
    if a.is_empty() || b.is_empty() || a == "." || b == "." {
        // The workspace root contains everything.
        return true;
    }
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

fn first_overlap<'a>(a: &'a [String], b: &'a [String]) -> Option<(&'a str, &'a str)> {
    for pa in a {
        for pb in b {
            if paths_overlap(pa, pb) {
                return Some((pa.as_str(), pb.as_str()));
            }
        }
    }
    None
}

/// Shared hot-spot files (`conventions.shared_files`) that a slice's text names but its
/// `owned_paths` do not cover.
fn unowned_shared_files(conv: &Conventions, texts: &[&str], owned_paths: &[String]) -> Vec<String> {
    conv.shared_files
        .iter()
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
        .filter(|f| texts.iter().any(|t| t.contains(f.as_str())))
        .filter(|f| !owned_paths.iter().any(|o| path_under(o, f)))
        .collect()
}

/// Whether `from` depends on `to`, directly or through other tickets.
fn depends_path(dag: &TicketDag, from: &str, to: &str) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack = vec![from];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(t) = dag.tickets.iter().find(|t| t.id == id) {
            for d in &t.depends_on {
                if d == to {
                    return true;
                }
                stack.push(d.as_str());
            }
        }
    }
    false
}

fn lint_criteria_and_paths(
    id: &str,
    criteria: &[String],
    owned_paths: &[String],
    paths_not_applicable: bool,
    out: &mut Vec<LintFinding>,
) {
    if criteria.len() > MAX_ACCEPTANCE_CRITERIA {
        out.push(LintFinding::new(
            "too_many_acceptance_criteria",
            id,
            lint_text(
                "too_many_acceptance_criteria",
                &[
                    ("count", criteria.len().to_string()),
                    (
                        "MAX_ACCEPTANCE_CRITERIA",
                        MAX_ACCEPTANCE_CRITERIA.to_string(),
                    ),
                ],
            ),
        ));
    }
    if criteria.is_empty() {
        out.push(LintFinding::new(
            "no_acceptance_criteria",
            id,
            lint_text("no_acceptance_criteria", &[]),
        ));
    }
    if owned_paths.is_empty() && !paths_not_applicable {
        out.push(LintFinding::new(
            "no_owned_paths",
            id,
            lint_text("no_owned_paths", &[]),
        ));
    }
}

/// Deterministic lint of a whole plan. `paths_not_applicable` holds the tickets that genuinely
/// touch no files (the planner said why).
pub fn lint_plan(
    dag: &TicketDag,
    gate_commands: &[String],
    paths_not_applicable: &HashSet<String>,
) -> Vec<LintFinding> {
    lint_plan_with(
        dag,
        gate_commands,
        paths_not_applicable,
        crate::config::DEFAULT_MAX_CRITICAL_PATH_RATIO,
    )
}

/// Plans of at least this many slices are checked for how wide they can run.
const PARALLELISM_MIN_SLICES: usize = 20;

/// Whether the slice's own text or owned paths name the component's files.
fn names_component(integration: &Ticket, component: &Ticket) -> bool {
    component
        .owned_paths
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .any(|p| {
            integration.description.contains(p)
                || integration.owned_paths.iter().any(|o| paths_overlap(o, p))
        })
}

/// Structure lints: hot-spot files, integration slices, and how wide the plan can run.
fn lint_structure(dag: &TicketDag, max_critical_path_ratio: f64, out: &mut Vec<LintFinding>) {
    let structured = dag
        .tickets
        .iter()
        .any(|t| t.kind != TicketKind::Vertical && t.kind != TicketKind::Skeleton)
        || dag.tickets.len() >= PARALLELISM_MIN_SLICES;
    if structured {
        for file in dag
            .conventions
            .shared_files
            .iter()
            .map(|f| f.trim())
            .filter(|f| !f.is_empty())
        {
            for t in &dag.tickets {
                if matches!(t.kind, TicketKind::Skeleton | TicketKind::Integration) {
                    continue;
                }
                if t.owned_paths.iter().any(|o| path_under(o, file)) {
                    out.push(LintFinding::new(
                        "shared_file_hot_spot",
                        t.id.clone(),
                        lint_text(
                            "shared_file_hot_spot",
                            &[
                                ("path", file.to_string()),
                                ("kind", t.kind.as_str().to_string()),
                            ],
                        ),
                    ));
                }
            }
        }
    }
    for t in dag
        .tickets
        .iter()
        .filter(|t| t.kind == TicketKind::Integration)
    {
        let components: Vec<&Ticket> = if t.integrates.is_empty() {
            dag.tickets
                .iter()
                .filter(|c| c.kind == TicketKind::Component && names_component(t, c))
                .collect()
        } else {
            dag.tickets
                .iter()
                .filter(|c| t.integrates.contains(&c.id))
                .collect()
        };
        for c in components {
            if !depends_path(dag, &t.id, &c.id) {
                out.push(LintFinding::new(
                    "integration_missing_component",
                    format!("{}+{}", t.id, c.id),
                    lint_text(
                        "integration_missing_component",
                        &[("a", t.id.clone()), ("b", c.id.clone())],
                    ),
                ));
            }
        }
    }
    let n = dag.tickets.len();
    if n < PARALLELISM_MIN_SLICES {
        return;
    }
    let Some(stats) = dag.plan_stats() else {
        return;
    };
    if stats.critical_path as f64 > max_critical_path_ratio * n as f64 {
        out.push(LintFinding::new(
            "critical_path_too_long",
            "plan",
            lint_text(
                "critical_path_too_long",
                &[
                    ("path_len", stats.critical_path.to_string()),
                    ("slice_count", n.to_string()),
                    (
                        "limit_percent",
                        format!("{:.0}", max_critical_path_ratio * 100.0),
                    ),
                    ("wave_width", format!("{:.1}", stats.average_wave_width)),
                ],
            ),
        ));
    }
    let skeletons: HashSet<&str> = dag
        .tickets
        .iter()
        .filter(|t| t.kind == TicketKind::Skeleton)
        .map(|t| t.id.as_str())
        .collect();
    let others: Vec<&Ticket> = dag
        .tickets
        .iter()
        .filter(|t| t.kind != TicketKind::Skeleton)
        .collect();
    let only_skeleton_deps = others
        .iter()
        .all(|t| t.depends_on.iter().all(|d| skeletons.contains(d.as_str())));
    let all_overlap = others.iter().all(|t| {
        others
            .iter()
            .any(|o| o.id != t.id && first_overlap(&t.owned_paths, &o.owned_paths).is_some())
    });
    if only_skeleton_deps && all_overlap {
        out.push(LintFinding::new(
            "no_dependencies_overlapping",
            "plan",
            lint_text("no_dependencies_overlapping", &[("count", n.to_string())]),
        ));
    }
}

/// [`lint_plan`] with the longest dependency chain limited to `max_critical_path_ratio` of the
/// slices (`[planning].max_critical_path_ratio`).
pub fn lint_plan_with(
    dag: &TicketDag,
    gate_commands: &[String],
    paths_not_applicable: &HashSet<String>,
    max_critical_path_ratio: f64,
) -> Vec<LintFinding> {
    let mut out = Vec::new();
    if dag.tickets.iter().any(|t| !t.gate_commands.is_empty()) {
        for ticket in dag.tickets.iter().filter(|t| t.gate_commands.is_empty()) {
            out.push(LintFinding::new(
                "missing_slice_gate",
                ticket.id.clone(),
                lint_text("missing_slice_gate", &[]),
            ));
        }
    }
    for ticket in &dag.tickets {
        lint_criteria_and_paths(
            &ticket.id,
            &ticket.acceptance_criteria,
            &ticket.owned_paths,
            paths_not_applicable.contains(&ticket.id),
            &mut out,
        );
    }
    // Tickets in the same wave have no dependency path between them: they can run together.
    if let Ok(waves) = dag.compute_parallel_waves() {
        let by_id: HashMap<&str, &Ticket> =
            dag.tickets.iter().map(|t| (t.id.as_str(), t)).collect();
        for wave in &waves {
            for (i, a) in wave.iter().enumerate() {
                for b in &wave[i + 1..] {
                    let (Some(ta), Some(tb)) = (by_id.get(a.as_str()), by_id.get(b.as_str()))
                    else {
                        continue;
                    };
                    if let Some((pa, pb)) = first_overlap(&ta.owned_paths, &tb.owned_paths) {
                        out.push(LintFinding::new(
                            "overlapping_owned_paths",
                            format!("{a}+{b}"),
                            lint_text(
                                "overlapping_owned_paths",
                                &[
                                    ("a", a.to_string()),
                                    ("b", b.to_string()),
                                    ("pa", pa.to_string()),
                                    (
                                        "more_paths",
                                        if pa == pb {
                                            String::new()
                                        } else {
                                            format!(" / `{pb}`")
                                        }
                                        .to_string(),
                                    ),
                                ],
                            ),
                        ));
                    }
                }
            }
        }
    }
    for ticket in dag
        .tickets
        .iter()
        .filter(|t| t.kind != TicketKind::Component)
    {
        let mut texts: Vec<&str> = vec![ticket.title.as_str(), ticket.description.as_str()];
        texts.extend(ticket.acceptance_criteria.iter().map(String::as_str));
        for file in unowned_shared_files(&dag.conventions, &texts, &ticket.owned_paths) {
            out.push(LintFinding::new(
                "shared_file_not_owned",
                ticket.id.clone(),
                lint_text("shared_file_not_owned", &[("path", file)]),
            ));
        }
    }
    for file in dag
        .conventions
        .shared_files
        .iter()
        .map(|f| f.trim())
        .filter(|f| !f.is_empty())
    {
        let owners: Vec<&Ticket> = dag
            .tickets
            .iter()
            .filter(|t| t.owned_paths.iter().any(|o| path_under(o, file)))
            .collect();
        for (i, a) in owners.iter().enumerate() {
            for b in &owners[i + 1..] {
                if !depends_path(dag, &a.id, &b.id) && !depends_path(dag, &b.id, &a.id) {
                    out.push(LintFinding::new(
                        "shared_file_unordered",
                        format!("{}+{}", a.id, b.id),
                        lint_text(
                            "shared_file_unordered",
                            &[
                                ("a", a.id.clone()),
                                ("b", b.id.clone()),
                                ("path", file.to_string()),
                            ],
                        ),
                    ));
                }
            }
        }
    }
    lint_structure(dag, max_critical_path_ratio, &mut out);
    for milestone in &dag.milestones {
        if milestone.required_tickets.len() > MAX_SLICES_PER_MILESTONE {
            out.push(LintFinding::new(
                "milestone_too_large",
                milestone.id.clone(),
                lint_text(
                    "milestone_too_large",
                    &[
                        ("milestone_id", milestone.id.to_string()),
                        ("count", milestone.required_tickets.len().to_string()),
                        (
                            "MAX_SLICES_PER_MILESTONE",
                            MAX_SLICES_PER_MILESTONE.to_string(),
                        ),
                    ],
                ),
            ));
        }
    }
    if gate_commands.iter().all(|c| c.trim().is_empty()) {
        out.push(LintFinding::new(
            "missing_gate_commands",
            "plan",
            lint_text("missing_gate_commands", &[]),
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Scaffold choice
// ---------------------------------------------------------------------------------------------

/// The id of the scaffold the planner picked, if it picked one.
fn chosen_scaffold_id(outline: &Outline) -> Option<&str> {
    let id = outline.scaffold.as_ref()?.id.trim();
    (!id.is_empty() && !id.eq_ignore_ascii_case("none")).then_some(id)
}

/// A value read from the resolved scaffold of `outline`, or empty text without one.
fn scaffold_value(
    source: &PromptSource,
    outline: &Outline,
    pick: impl Fn(&Outline, &crate::scaffold::Scaffold) -> String,
) -> String {
    let Some(choice) = &outline.scaffold_choice else {
        return String::new();
    };
    crate::scaffold::load(&source.root, &choice.id)
        .map(|s| pick(outline, &s))
        .unwrap_or_default()
}

/// The tests the scaffold ships, one line per file, as the area prompt lists them.
fn rendered_tests(outline: &Outline, scaffold: &crate::scaffold::Scaffold) -> String {
    let Some(tests) = scaffold_tests_of(outline, scaffold) else {
        return String::new();
    };
    let mut files: Vec<String> = Vec::new();
    for t in &tests {
        if !files.contains(&t.file) {
            files.push(t.file.clone());
        }
    }
    files
        .iter()
        .map(|f| {
            let names: Vec<&str> = tests
                .iter()
                .filter(|t| &t.file == f)
                .map(|t| t.name.as_str())
                .collect();
            format!("  - `{f}`: {}", names.join(", "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn scaffold_tests_of(
    outline: &Outline,
    scaffold: &crate::scaffold::Scaffold,
) -> Option<Vec<crate::scaffold::ScaffoldTest>> {
    let choice = outline.scaffold_choice.as_ref()?;
    let params = crate::scaffold::resolve_choice(scaffold, choice).ok()?;
    crate::scaffold::scaffold_tests(scaffold, &params).ok()
}

/// A slice whose text asks for behaviour a scaffold test asserts as an error (an unknown or
/// invalid command, argument or flag) must own that test file, so changing it is in scope.
fn lint_scaffold_tests(
    root: &Path,
    outline: &Outline,
    epic: &OutlineEpic,
    slices: &[SliceSpec],
) -> Vec<LintFinding> {
    let Some(choice) = &outline.scaffold_choice else {
        return Vec::new();
    };
    let Ok(scaffold) = crate::scaffold::load(root, &choice.id) else {
        return Vec::new();
    };
    let Some(tests) = scaffold_tests_of(outline, &scaffold) else {
        return Vec::new();
    };
    const TRIGGERS: [&str; 4] = ["unknown", "invalid", "unsupported", "unrecognized"];
    const COMMANDISH: [&str; 6] = [
        "command",
        "argument",
        "subcommand",
        "flag",
        "option",
        "verb",
    ];
    let mut out = Vec::new();
    for slice in slices {
        let text = format!(
            "{} {} {}",
            slice.title,
            slice.description,
            slice.acceptance_criteria.join(" ")
        )
        .to_lowercase();
        for test in &tests {
            let name = test.name.to_lowercase();
            let Some(trigger) = TRIGGERS.iter().find(|t| name.contains(**t)) else {
                continue;
            };
            let needs_command = COMMANDISH.iter().any(|w| name.contains(w));
            if !text.contains(trigger)
                || (needs_command && !COMMANDISH.iter().any(|w| text.contains(w)))
            {
                continue;
            }
            let owned = slice.owned_paths.iter().any(|p| {
                let p = p.trim().trim_end_matches('/');
                test.file == p || test.file.starts_with(&format!("{p}/"))
            });
            if !owned {
                out.push(LintFinding::new(
                    "scaffold_test_conflict",
                    format!("{}/{}", epic.id, slice.key),
                    lint_text(
                        "scaffold_test_conflict",
                        &[
                            ("test", test.name.clone()),
                            ("file", test.file.clone()),
                            ("word", (*trigger).to_string()),
                        ],
                    ),
                ));
            }
        }
    }
    out
}

/// The scaffold's guide with the plan's parameters filled in.
fn rendered_guide(outline: &Outline, scaffold: &crate::scaffold::Scaffold) -> String {
    let Some(choice) = &outline.scaffold_choice else {
        return String::new();
    };
    crate::scaffold::resolve_choice(scaffold, choice)
        .and_then(|params| crate::scaffold::render_guide(scaffold, &params))
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

/// The planner's parameter values with `project_name` and `areas` filled in from the request and
/// the outline when the scaffold declares them and the planner left them out.
fn scaffold_params(
    outline: &Outline,
    project_name: &str,
    spec: &crate::scaffold::ScaffoldSpec,
) -> BTreeMap<String, serde_json::Value> {
    let mut params = outline
        .scaffold
        .as_ref()
        .map(|s| s.parameters.clone())
        .unwrap_or_default();
    let declares = |name: &str, kind: &str| {
        spec.parameters
            .iter()
            .any(|p| p.name == name && p.kind == kind)
    };
    if declares("project_name", "string") && !params.contains_key("project_name") {
        params.insert(
            "project_name".into(),
            serde_json::Value::String(project_name.trim().to_string()),
        );
    }
    if declares("areas", "list") && !params.contains_key("areas") {
        let skip = usize::from(outline.epics.len() > 1);
        let mut slugs = HashSet::new();
        let areas: Vec<String> = outline
            .epics
            .iter()
            .skip(skip)
            .map(|e| {
                let title = if e.title.trim().is_empty() {
                    e.id.clone()
                } else {
                    e.title.trim().to_string()
                };
                if slugs.insert(crate::scaffold::slugify(&title)) {
                    title
                } else {
                    format!("{title} {}", e.id)
                }
            })
            .collect();
        params.insert("areas".into(), serde_json::Value::from(areas));
    }
    params
}

fn justified(outline: &Outline, key: &str) -> bool {
    outline
        .scaffold
        .as_ref()
        .and_then(|s| s.overrides.get(key))
        .is_some_and(|reason| !reason.trim().is_empty())
}

/// What the planner set differently from the scaffold, without saying why: `(key, what)`.
fn scaffold_conflicts(
    outline: &Outline,
    defaults: &crate::scaffold::PlanDefaults,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let scalars = [
        (
            "conventions.module_naming",
            outline.conventions.module_naming.trim(),
            defaults.conventions.module_naming.trim(),
        ),
        (
            "conventions.test_location",
            outline.conventions.test_location.trim(),
            defaults.conventions.test_location.trim(),
        ),
        (
            "conventions.test_naming",
            outline.conventions.test_naming.trim(),
            defaults.conventions.test_naming.trim(),
        ),
    ];
    for (key, planner, scaffold) in scalars {
        if !planner.is_empty()
            && !scaffold.is_empty()
            && planner != scaffold
            && !justified(outline, key)
        {
            out.push((
                key.to_string(),
                format!("`{planner}` where the scaffold says `{scaffold}`"),
            ));
        }
    }
    if let (Some(planner), Some(scaffold)) = (&outline.launch_config, &defaults.launch) {
        if planner != scaffold && !justified(outline, "launch_config") {
            out.push((
                "launch_config".into(),
                "a launch configuration that differs from the scaffold's".into(),
            ));
        }
    }
    out
}

/// Resolve the planner's scaffold pick against the workspace's scaffolds.
fn resolve_scaffold(
    outline: &Outline,
    root: &Path,
    project_name: &str,
) -> Result<
    (
        crate::scaffold::Scaffold,
        crate::scaffold::Resolved,
        crate::scaffold::PlanDefaults,
    ),
    Vec<String>,
> {
    let id = chosen_scaffold_id(outline).unwrap_or_default();
    let scaffold = crate::scaffold::load(root, id).map_err(|e| vec![e.to_string()])?;
    let params = scaffold_params(outline, project_name, &scaffold.spec);
    let resolved = crate::scaffold::resolve_params(&scaffold.spec, &params)?;
    let defaults =
        crate::scaffold::plan_defaults(&scaffold, &resolved).map_err(|e| vec![e.to_string()])?;
    Ok((scaffold, resolved, defaults))
}

fn lint_scaffold(outline: &Outline, root: &Path, project_name: &str) -> Vec<LintFinding> {
    let mut out = Vec::new();
    let Some(id) = chosen_scaffold_id(outline) else {
        // An explicit `none` needs its reason; a plan that says nothing about scaffolds is fine.
        if outline
            .scaffold
            .as_ref()
            .is_some_and(|s| s.reason.trim().is_empty())
        {
            out.push(LintFinding::new(
                "scaffold_reason_missing",
                "scaffold",
                lint_text("scaffold_reason_missing", &[]),
            ));
        }
        return out;
    };
    let registry = crate::scaffold::registry(root);
    if let Err(e) = registry.get(id) {
        out.push(LintFinding::new(
            "unknown_scaffold",
            "scaffold",
            lint_text("unknown_scaffold", &[("problem", e.to_string())]),
        ));
        return out;
    }
    match resolve_scaffold(outline, root, project_name) {
        Err(problems) => {
            for problem in problems {
                out.push(LintFinding::new(
                    "scaffold_parameters",
                    "scaffold",
                    lint_text("scaffold_parameters", &[("problem", problem)]),
                ));
            }
        }
        Ok((_, _, defaults)) => {
            for (key, what) in scaffold_conflicts(outline, &defaults) {
                out.push(LintFinding::new(
                    "scaffold_conflict",
                    "scaffold",
                    lint_text("scaffold_conflict", &[("key", key), ("what", what)]),
                ));
            }
        }
    }
    out
}

/// Union of two lists, `first` before `extra`, without repeats.
fn union_lists(first: &[String], extra: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in first.iter().chain(extra) {
        let item = item.trim();
        if !item.is_empty() && !out.iter().any(|x| x == item) {
            out.push(item.to_string());
        }
    }
    out
}

/// Merge a scaffold's defaults into the outline (see [`inherit_scaffold`]).
fn apply_scaffold_defaults(outline: &mut Outline, defaults: &crate::scaffold::PlanDefaults) {
    let kept: HashSet<&str> = [
        "conventions.module_naming",
        "conventions.test_location",
        "conventions.test_naming",
    ]
    .into_iter()
    .filter(|key| justified(outline, key))
    .collect();
    let keep_planner = |key: &str| kept.contains(key);
    let keep_launch = justified(outline, "launch_config");
    let conv = &mut outline.conventions;
    let scaffold_conv = &defaults.conventions;
    conv.source_roots = union_lists(&scaffold_conv.source_roots, &conv.source_roots);
    conv.entry_points = union_lists(&scaffold_conv.entry_points, &conv.entry_points);
    conv.shared_files = union_lists(&scaffold_conv.shared_files, &conv.shared_files);
    conv.registration_points = union_lists(
        &scaffold_conv.registration_points,
        &conv.registration_points,
    );
    conv.e2e_test_globs = union_lists(&scaffold_conv.e2e_test_globs, &conv.e2e_test_globs);
    conv.e2e_forbidden_patterns = union_lists(
        &scaffold_conv.e2e_forbidden_patterns,
        &conv.e2e_forbidden_patterns,
    );
    // The smoke command is the scaffold's own (it knows how its app starts).
    if !scaffold_conv.app_smoke.trim().is_empty() {
        conv.app_smoke = scaffold_conv.app_smoke.clone();
    }
    // So is the UI guide: the scaffold copies it into the project.
    if !scaffold_conv.ui_guide.trim().is_empty() {
        conv.ui_guide = scaffold_conv.ui_guide.clone();
    }
    let pick = |planner: &str, scaffold: &str, key: &str| -> String {
        if planner.trim().is_empty() || !keep_planner(key) {
            if scaffold.trim().is_empty() {
                planner.to_string()
            } else {
                scaffold.to_string()
            }
        } else {
            planner.to_string()
        }
    };
    conv.module_naming = pick(
        &conv.module_naming,
        &scaffold_conv.module_naming,
        "conventions.module_naming",
    );
    conv.test_location = pick(
        &conv.test_location,
        &scaffold_conv.test_location,
        "conventions.test_location",
    );
    conv.test_naming = pick(
        &conv.test_naming,
        &scaffold_conv.test_naming,
        "conventions.test_naming",
    );
    outline.gate_commands = union_lists(&defaults.gate_commands, &outline.gate_commands);
    outline.setup_commands = union_lists(&defaults.setup_commands, &outline.setup_commands);
    outline.ignore_patterns = union_lists(&defaults.ignore_patterns, &outline.ignore_patterns);
    let mut prerequisites = defaults.prerequisites.clone();
    for p in &outline.prerequisites {
        if !prerequisites.iter().any(|q| q.name == p.name) {
            prerequisites.push(p.clone());
        }
    }
    outline.prerequisites = prerequisites;
    if let Some(launch) = defaults.launch.clone() {
        if outline.launch_config.is_none() || !keep_launch {
            outline.launch_config = Some(launch);
        }
    }
}

/// Make the scaffold's conventions, gates, setup, prerequisites, ignore patterns and launch
/// config the plan's defaults: the planner's additions stay, its contradictions (unless it
/// justified them) give way. Without a usable choice the scaffold is dropped with a warning.
fn inherit_scaffold(
    outline: &mut Outline,
    root: &Path,
    project_name: &str,
    warnings: &mut Vec<LintFinding>,
) {
    outline.scaffold_choice = None;
    if chosen_scaffold_id(outline).is_none() {
        return;
    }
    let (scaffold, resolved, defaults) = match resolve_scaffold(outline, root, project_name) {
        Ok(found) => found,
        Err(problems) => {
            warnings.push(LintFinding::new(
                "scaffold_dropped",
                "scaffold",
                lint_text("scaffold_dropped", &[("problems", problems.join("; "))]),
            ));
            outline.scaffold = None;
            return;
        }
    };
    for (key, what) in scaffold_conflicts(outline, &defaults) {
        warnings.push(LintFinding::new(
            "scaffold_conflict",
            "scaffold",
            lint_text("scaffold_conflict", &[("key", key), ("what", what)]),
        ));
    }
    apply_scaffold_defaults(outline, &defaults);
    let reason = outline
        .scaffold
        .as_ref()
        .map(|s| s.reason.trim().to_string())
        .unwrap_or_default();
    outline.scaffold_choice = Some(ScaffoldChoice {
        id: scaffold.spec.id.clone(),
        reason,
        parameters: resolved.to_json(),
    });
}

/// What the scan knows about an existing project replaces what the planner would guess: no
/// scaffold, the detected commands as gates and setup, the detected layout as conventions.
fn apply_import_facts(outline: &mut Outline, dossier: &crate::import::Dossier) {
    outline.import = true;
    outline.scaffold = None;
    outline.scaffold_choice = None;
    let gates = dossier.gate_commands();
    if !gates.is_empty() {
        outline.gate_commands = gates;
    }
    let setup = dossier.setup_commands();
    if !setup.is_empty() {
        outline.setup_commands = setup;
    }
    let found = &dossier.conventions;
    let conv = &mut outline.conventions;
    if !found.source_roots.is_empty() {
        conv.source_roots = found.source_roots.clone();
    }
    if !found.test_location.trim().is_empty() {
        conv.test_location = found.test_location.clone();
    }
    if !found.test_naming.trim().is_empty() {
        conv.test_naming = found.test_naming.clone();
    }
    conv.entry_points = union_lists(&found.entry_points, &conv.entry_points);
    if !found.e2e_test_globs.is_empty() {
        conv.e2e_test_globs = found.e2e_test_globs.clone();
    }
}

/// An import without a real-app end-to-end harness starts with building one.
fn lint_import_outline(outline: &Outline, dossier: &crate::import::Dossier) -> Vec<LintFinding> {
    if !dossier.needs_e2e_harness {
        return Vec::new();
    }
    let names_harness = outline.epics.first().is_some_and(|epic| {
        let text = format!("{} {}", epic.title, epic.scope).to_ascii_lowercase();
        ["e2e", "end-to-end", "end to end", "harness"]
            .iter()
            .any(|w| text.contains(w))
    });
    if names_harness {
        return Vec::new();
    }
    vec![LintFinding::new(
        "import_missing_harness",
        "plan",
        lint_text("import_missing_harness", &[]),
    )]
}

fn lint_outline(outline: &Outline, root: &Path, project_name: &str) -> Vec<LintFinding> {
    let mut out = lint_scaffold(outline, root, project_name);
    // What the scaffold supplies (launch config, gates, source roots) is not missing.
    let merged;
    let outline = match resolve_scaffold(outline, root, project_name) {
        Ok((_, _, defaults)) if chosen_scaffold_id(outline).is_some() => {
            let mut copy = outline.clone();
            apply_scaffold_defaults(&mut copy, &defaults);
            merged = copy;
            &merged
        }
        _ => outline,
    };
    if outline
        .conventions
        .source_roots
        .iter()
        .all(|r| r.trim().is_empty())
    {
        out.push(LintFinding::new(
            "no_source_roots",
            "plan",
            lint_text("no_source_roots", &[]),
        ));
    }
    for (idx, prerequisite) in outline.prerequisites.iter().enumerate() {
        if prerequisite.name.trim().is_empty() || prerequisite.check.trim().is_empty() {
            out.push(LintFinding::new(
                "incomplete_prerequisite",
                format!("prerequisites[{idx}]"),
                lint_text("incomplete_prerequisite", &[]),
            ));
        }
    }
    let layers = outline.architectural_layers.join(" | ");
    if outline.output_layers.is_empty() {
        out.push(LintFinding::new(
            "unknown_output_layer",
            "plan",
            lint_text("unknown_output_layer.empty", &[("layers", layers.clone())]),
        ));
    }
    for layer in unknown_output_layers(outline) {
        out.push(LintFinding::new(
            "unknown_output_layer",
            "plan",
            lint_text(
                "unknown_output_layer",
                &[("layer", layer), ("layers", layers.clone())],
            ),
        ));
    }
    if outline.gate_commands.iter().all(|c| c.trim().is_empty()) {
        out.push(LintFinding::new(
            "missing_gate_commands",
            "plan",
            lint_text("missing_gate_commands.2", &[]),
        ));
    }
    let launch_ok = outline.launch_config.as_ref().is_some_and(|l| {
        !l.stable.command.trim().is_empty() && !l.experimental.command.trim().is_empty()
    });
    if !launch_ok {
        out.push(LintFinding::new(
            "missing_launch_commands",
            "plan",
            lint_text("missing_launch_commands", &[]),
        ));
    }
    if outline.stack_justification.trim().is_empty() {
        out.push(LintFinding::new(
            "missing_stack_justification",
            "plan",
            lint_text("missing_stack_justification", &[]),
        ));
    }
    let milestone_ids: HashSet<&str> = outline.milestones.iter().map(|m| m.id.as_str()).collect();
    let epic_ids: HashSet<&str> = outline.epics.iter().map(|e| e.id.as_str()).collect();
    for epic in &outline.epics {
        if !milestone_ids.contains(epic.milestone_id.as_str()) {
            out.push(LintFinding::new(
                "unknown_milestone",
                epic.id.clone(),
                lint_text(
                    "unknown_milestone",
                    &[
                        ("epic_id", epic.id.to_string()),
                        ("milestone_id", epic.milestone_id.to_string()),
                    ],
                ),
            ));
        }
        for dep in &epic.depends_on {
            if dep == &epic.id || !epic_ids.contains(dep.as_str()) {
                out.push(LintFinding::new(
                    "unknown_dependency",
                    epic.id.clone(),
                    lint_text(
                        "unknown_dependency",
                        &[("epic_id", epic.id.to_string()), ("dep", dep.to_string())],
                    ),
                ));
            }
        }
    }
    if epic_cycle(&outline.epics).is_some() {
        out.push(LintFinding::new(
            "dependency_cycle",
            "plan",
            lint_text("dependency_cycle", &[]),
        ));
    }
    out
}

/// An epic that is part of a dependency cycle, if any.
fn epic_cycle(epics: &[OutlineEpic]) -> Option<String> {
    let ids: HashSet<&str> = epics.iter().map(|e| e.id.as_str()).collect();
    let mut remaining: HashMap<&str, HashSet<&str>> = epics
        .iter()
        .map(|e| {
            (
                e.id.as_str(),
                e.depends_on
                    .iter()
                    .map(String::as_str)
                    .filter(|d| ids.contains(d) && *d != e.id)
                    .collect(),
            )
        })
        .collect();
    loop {
        let ready: Vec<&str> = remaining
            .iter()
            .filter(|(_, deps)| deps.is_empty())
            .map(|(id, _)| *id)
            .collect();
        if ready.is_empty() {
            let mut left: Vec<&str> = remaining.keys().copied().collect();
            left.sort_unstable();
            return left.first().map(|s| s.to_string());
        }
        for id in &ready {
            remaining.remove(id);
        }
        for deps in remaining.values_mut() {
            for id in &ready {
                deps.remove(id);
            }
        }
        if remaining.is_empty() {
            return None;
        }
    }
}

fn split_epic_ref(dep: &str) -> Option<&str> {
    let trimmed = dep.trim();
    trimmed
        .strip_prefix("epic:")
        .or_else(|| trimmed.strip_prefix("EPIC:"))
        .map(str::trim)
}

/// In-epic slice keys in dependency order, or `None` when they form a cycle.
fn slice_waves(slices: &[SliceSpec]) -> Option<Vec<Vec<usize>>> {
    let index: HashMap<&str, usize> = slices
        .iter()
        .enumerate()
        .map(|(i, s)| (s.key.as_str(), i))
        .collect();
    let mut deps: Vec<HashSet<usize>> = slices
        .iter()
        .enumerate()
        .map(|(i, s)| {
            s.depends_on
                .iter()
                .filter(|d| split_epic_ref(d).is_none())
                .filter_map(|d| index.get(d.trim()).copied())
                .filter(|&j| j != i)
                .collect()
        })
        .collect();
    let mut done = vec![false; slices.len()];
    let mut waves = Vec::new();
    while done.iter().any(|d| !d) {
        let wave: Vec<usize> = (0..slices.len())
            .filter(|&i| !done[i] && deps[i].is_empty())
            .collect();
        if wave.is_empty() {
            return None;
        }
        for &i in &wave {
            done[i] = true;
        }
        for dep in deps.iter_mut() {
            for i in &wave {
                dep.remove(i);
            }
        }
        waves.push(wave);
    }
    Some(waves)
}

fn lint_epic(
    root: &Path,
    outline: &Outline,
    epic: &OutlineEpic,
    slices: &[SliceSpec],
    domains: &crate::domains::DomainMap,
) -> Vec<LintFinding> {
    let mut out = Vec::new();
    if slices.is_empty() {
        out.push(LintFinding::new(
            "no_slices",
            epic.id.clone(),
            lint_text("no_slices", &[]),
        ));
        return out;
    }
    let label = |slice: &SliceSpec| format!("{}/{}", epic.id, slice.key);
    let keys: HashSet<&str> = slices.iter().map(|s| s.key.as_str()).collect();
    let layers: HashSet<&str> = outline
        .architectural_layers
        .iter()
        .map(String::as_str)
        .collect();
    let outputs: HashSet<&str> = outline.output_layers.iter().map(String::as_str).collect();
    let allowed_epics: HashSet<&str> = epic.depends_on.iter().map(String::as_str).collect();
    let roots: Vec<&str> = outline
        .conventions
        .source_roots
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty())
        .collect();
    let known_prerequisites: HashSet<&str> = outline
        .prerequisites
        .iter()
        .map(|p| p.name.trim())
        .collect();
    let with_gate = slices
        .iter()
        .filter(|s| !clean(&s.gate_commands).is_empty())
        .count();
    for slice in slices {
        if slice.ticket_kind() == TicketKind::Component {
            // A component never touches the shell: it owns no shared file.
            let owned = clean(&slice.owned_paths);
            for file in outline
                .conventions
                .shared_files
                .iter()
                .map(|f| f.trim())
                .filter(|f| !f.is_empty())
                .filter(|f| owned.iter().any(|o| path_under(o, f)))
            {
                out.push(LintFinding::new(
                    "shared_file_hot_spot",
                    label(slice),
                    lint_text(
                        "shared_file_hot_spot",
                        &[
                            ("path", file.to_string()),
                            ("kind", "component".to_string()),
                        ],
                    ),
                ));
            }
            continue;
        }
        let mut texts: Vec<&str> = vec![slice.title.as_str(), slice.description.as_str()];
        texts.extend(slice.acceptance_criteria.iter().map(String::as_str));
        for file in unowned_shared_files(&outline.conventions, &texts, &clean(&slice.owned_paths)) {
            out.push(LintFinding::new(
                "shared_file_not_owned",
                label(slice),
                lint_text("shared_file_not_owned", &[("path", file)]),
            ));
        }
    }
    for slice in slices {
        for path in clean(&slice.owned_paths) {
            if !roots.is_empty() && !roots.iter().any(|root| path_under(root, &path)) {
                out.push(LintFinding::new(
                    "path_outside_roots",
                    label(slice),
                    lint_text(
                        "path_outside_roots",
                        &[
                            ("path", path.to_string()),
                            ("roots", roots.join(", ").to_string()),
                        ],
                    ),
                ));
            }
        }
        if with_gate > 0 && clean(&slice.gate_commands).is_empty() {
            out.push(LintFinding::new(
                "missing_slice_gate",
                label(slice),
                lint_text("missing_slice_gate.2", &[]),
            ));
        }
        for name in clean(&slice.requires) {
            if !known_prerequisites.contains(name.as_str()) {
                out.push(LintFinding::new(
                    "unknown_prerequisite",
                    label(slice),
                    lint_text(
                        "unknown_prerequisite",
                        &[
                            ("name", name.to_string()),
                            (
                                "prerequisites",
                                outline
                                    .prerequisites
                                    .iter()
                                    .map(|p| p.name.trim())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                                    .to_string(),
                            ),
                        ],
                    ),
                ));
            }
        }
        if let crate::domains::Classified::Spans(names) =
            domains.classify(&clean(&slice.owned_paths))
        {
            out.push(LintFinding::new(
                "spans_domains",
                label(slice),
                lint_text("spans_domains", &[("domains", names.join(" and "))]),
            ));
        }
        if let Some(flow) = slice
            .flow
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty())
        {
            if !domains.knows_flow(flow) {
                out.push(LintFinding::new(
                    "unknown_flow",
                    label(slice),
                    lint_text("unknown_flow", &[("flow", flow.to_string())]),
                ));
            }
        }
        lint_criteria_and_paths(
            &label(slice),
            &slice.acceptance_criteria,
            &slice.owned_paths,
            slice
                .no_owned_paths_reason
                .as_deref()
                .is_some_and(|r| !r.trim().is_empty()),
            &mut out,
        );
        for layer in &slice.layers_impacted {
            if !layers.contains(layer.as_str()) {
                out.push(LintFinding::new(
                    "unknown_layer",
                    label(slice),
                    lint_text(
                        "unknown_layer",
                        &[
                            ("layer", layer.to_string()),
                            (
                                "layers",
                                outline.architectural_layers.join(" | ").to_string(),
                            ),
                        ],
                    ),
                ));
            }
        }
        if slice.ticket_kind() != TicketKind::Skeleton {
            let distinct: HashSet<&str> = slice
                .layers_impacted
                .iter()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect();
            if distinct.len() < 2 {
                out.push(LintFinding::new(
                    "single_layer",
                    label(slice),
                    lint_text(
                        "single_layer",
                        &[
                            (
                                "layer",
                                distinct
                                    .iter()
                                    .next()
                                    .map(|l| l.to_string())
                                    .unwrap_or_else(|| "no".to_string()),
                            ),
                            ("layers", outline.architectural_layers.join(" | ")),
                        ],
                    ),
                ));
            }
            // A preference only: the finding is reported, nothing repairs or blocks on it.
            if !slice
                .layers_impacted
                .iter()
                .any(|l| outputs.contains(l.as_str()))
            {
                out.push(LintFinding::new(
                    "not_vertical",
                    label(slice),
                    lint_text(
                        "not_vertical",
                        &[("layers", outline.output_layers.join(" | ").to_string())],
                    ),
                ));
            }
        }
        for dep in &slice.depends_on {
            match split_epic_ref(dep) {
                Some(other) => {
                    if !allowed_epics.contains(other) {
                        out.push(LintFinding::new(
                            "unknown_dependency",
                            label(slice),
                            lint_text(
                                "unknown_dependency.2",
                                &[
                                    ("other", other.to_string()),
                                    (
                                        "allowed",
                                        if epic.depends_on.is_empty() {
                                            "(none)".to_string()
                                        } else {
                                            epic.depends_on.join(", ")
                                        }
                                        .to_string(),
                                    ),
                                ],
                            ),
                        ));
                    }
                }
                None => {
                    if dep.trim() == slice.key || !keys.contains(dep.trim()) {
                        out.push(LintFinding::new(
                            "unknown_dependency",
                            label(slice),
                            lint_text("unknown_dependency.3", &[("dep", dep.to_string())]),
                        ));
                    }
                }
            }
        }
    }
    match slice_waves(slices) {
        None => out.push(LintFinding::new(
            "dependency_cycle",
            epic.id.clone(),
            lint_text("dependency_cycle.2", &[]),
        )),
        Some(waves) => {
            for wave in waves {
                for (i, &a) in wave.iter().enumerate() {
                    for &b in &wave[i + 1..] {
                        if let Some((pa, _)) =
                            first_overlap(&slices[a].owned_paths, &slices[b].owned_paths)
                        {
                            out.push(LintFinding::new(
                                "overlapping_owned_paths",
                                format!("{}+{}", label(&slices[a]), label(&slices[b])),
                                lint_text(
                                    "overlapping_owned_paths.2",
                                    &[
                                        ("first", slices[a].key.to_string()),
                                        ("second", slices[b].key.to_string()),
                                        ("pa", pa.to_string()),
                                    ],
                                ),
                            ));
                        }
                    }
                }
            }
        }
    }
    if slices.len() > MAX_SLICES_PER_MILESTONE {
        out.push(LintFinding::new(
            "milestone_too_large",
            epic.id.clone(),
            lint_text(
                "milestone_too_large.2",
                &[
                    ("count", slices.len().to_string()),
                    (
                        "MAX_SLICES_PER_MILESTONE",
                        MAX_SLICES_PER_MILESTONE.to_string(),
                    ),
                ],
            ),
        ));
    }
    out.extend(lint_scaffold_tests(root, outline, epic, slices));
    out
}

// ---------------------------------------------------------------------------------------------
// Planner calls
// ---------------------------------------------------------------------------------------------

/// A pair that is out of usage during plan generation.
struct PlanWait {
    pair: AgentPair,
    since: u64,
    resume_at: Option<u64>,
    next_probe: u64,
    probes: u32,
}

struct Caller<'a> {
    config: &'a PrismConfig,
    registry: &'a dyn HarnessRegistry,
    /// Role `planner` with the model this plan uses.
    agent: ResolvedAgent,
    /// Workspace whose prompt templates are read (probe prompts, captures).
    prompt_root: &'a Path,
    working_dir: &'a Path,
    calls: Mutex<Vec<PlanningCall>>,
    exhausted: Mutex<Vec<PlanWait>>,
    progress: &'a (dyn Fn(PlanProgress) + Sync),
    cancel: Option<&'a crate::clone::CancelFlag>,
}

fn epoch_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Caller<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.is_cancelled())
    }

    fn record(&self, label: &str, model: &str, usage: TokenUsage) {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(PlanningCall {
                label: label.to_string(),
                model: model.to_string(),
                usage,
            });
    }

    /// The pair to call now, or the wait entry of the pair everything hangs on.
    fn choose(&self) -> Result<(AgentPair, bool), (AgentPair, u64)> {
        let exhausted = self.exhausted.lock().unwrap_or_else(|e| e.into_inner());
        let is_out = |pair: &AgentPair| exhausted.iter().any(|w| &w.pair == pair);
        match choose_agent(self.config, &self.agent, &is_out) {
            AgentChoice::Run { pair, fallback } => Ok((pair, fallback)),
            AgentChoice::Wait { waiting_on } => {
                let wake = exhausted.iter().map(|w| w.next_probe).min().unwrap_or(0);
                Err((waiting_on, wake))
            }
        }
    }

    /// Everything is out of usage: sleep until the earliest resume or probe time, probe what is
    /// due and release what recovered. Errors when the longest allowed wait has passed or PRISM
    /// is shutting down.
    fn wait_for_usage(&self, waiting_on: &AgentPair, wake: u64) -> Result<(), String> {
        let runner_cfg = self.config.runner_config();
        (self.progress)(PlanProgress::WaitingForUsage {
            harness: waiting_on.harness.clone(),
            model: waiting_on.model.clone(),
            until_epoch_secs: wake,
        });
        while epoch_now() < wake {
            if crate::process_util::shutdown_requested() {
                return Err("interrupted while waiting for usage".to_string());
            }
            if self.cancelled() {
                return Err("planning was cancelled".to_string());
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let due: Vec<AgentPair> = {
            let mut exhausted = self.exhausted.lock().unwrap_or_else(|e| e.into_inner());
            let now = epoch_now();
            let due = exhausted
                .iter()
                .filter(|w| now >= w.next_probe)
                .map(|w| w.pair.clone())
                .collect();
            // Claim the probes: several capability areas wait at the same time.
            for wait in exhausted.iter_mut().filter(|w| now >= w.next_probe) {
                wait.next_probe = now + 60;
            }
            due
        };
        for pair in due {
            let probe = probe_pair(self.registry, self.prompt_root, &pair, PHASE_USAGE_PROBE);
            if let Some(usage) = probe.usage.clone() {
                self.record("usage probe", &pair.model, usage);
            }
            let mut exhausted = self.exhausted.lock().unwrap_or_else(|e| e.into_inner());
            let now = epoch_now();
            if probe.succeeded() {
                exhausted.retain(|w| w.pair != pair);
                continue;
            }
            if let Some(wait) = exhausted.iter_mut().find(|w| w.pair == pair) {
                wait.probes += 1;
                wait.resume_at = probe.resume_at_epoch_secs.or(wait.resume_at);
                wait.next_probe = wait.resume_at.filter(|at| *at > now).unwrap_or_else(|| {
                    now + probe_delay_secs(&runner_cfg.usage_probe_secs, wait.probes).max(1)
                });
                if now.saturating_sub(wait.since) >= runner_cfg.max_usage_wait_secs {
                    return Err(format!(
                        "{} has been out of usage for longer than [runner].max_usage_wait_secs = {}; the stages finished so far are kept, continue later with --resume",
                        pair.label(),
                        runner_cfg.max_usage_wait_secs
                    ));
                }
            }
        }
        Ok(())
    }

    /// One planner dispatch; returns the reply text. Usage is recorded for every dispatch that
    /// produced output. A usage limit is handled as in a run: the pair is marked out of usage,
    /// the role's fallback pair takes over, or the call waits until usage is back.
    fn call(&self, label: &str, prompt: String) -> Result<String, String> {
        let runner_cfg = self.config.runner_config();
        loop {
            if self.cancelled() {
                return Err("planning was cancelled".to_string());
            }
            let (pair, _fallback) = match self.choose() {
                Ok(choice) => choice,
                Err((waiting_on, wake)) => {
                    self.wait_for_usage(&waiting_on, wake)?;
                    continue;
                }
            };
            let adapter = self
                .registry
                .adapter(&pair.harness)
                .map_err(|e| e.to_string())?;
            let invocation = HarnessInvocation {
                working_dir: self.working_dir.to_path_buf(),
                prompt: prompt.clone(),
                model: Some(pair.model.clone()),
                skill_file: None,
                env: vec![
                    ("PRISM_MODEL".into(), pair.model.clone()),
                    ("PRISM_HARNESS".into(), pair.harness.clone()),
                    ("PRISM_STATE_ID".into(), crate::runner::PLANNER_ROLE.into()),
                    ("PRISM_EXECUTION_PHASE".into(), "plan_generation".into()),
                    ("PRISM_PLAN_STEP".into(), label.to_string()),
                    (
                        "PRISM_WORKSPACE_ROOT".into(),
                        self.prompt_root.display().to_string(),
                    ),
                ],
                resume_session: None,
            };
            match adapter.invoke(&invocation) {
                Ok(output) => {
                    let usage = match &output.usage {
                        Some(reported) => TokenUsage {
                            dispatches: 1,
                            estimated: false,
                            ..reported.clone()
                        },
                        None => TokenUsage::estimate(&invocation.prompt, &output.stdout),
                    };
                    self.record(label, &pair.model, usage);
                    return Ok(output.stdout);
                }
                Err(err) => {
                    let now = epoch_now();
                    let Some(limit) = usage_limit_from_error(self.prompt_root, &err, now) else {
                        return Err(err.to_string());
                    };
                    if crate::process_util::shutdown_requested() {
                        return Err(err.to_string());
                    }
                    let newly = {
                        let mut exhausted =
                            self.exhausted.lock().unwrap_or_else(|e| e.into_inner());
                        if exhausted.iter().any(|w| w.pair == pair) {
                            false
                        } else {
                            exhausted.push(PlanWait {
                                pair: pair.clone(),
                                since: now,
                                resume_at: limit.resume_at_epoch_secs,
                                next_probe: limit
                                    .resume_at_epoch_secs
                                    .filter(|at| *at > now)
                                    .unwrap_or_else(|| {
                                        now + probe_delay_secs(&runner_cfg.usage_probe_secs, 0)
                                    }),
                                probes: 0,
                            });
                            true
                        }
                    };
                    if newly {
                        let outcome = capture_usage_limit(
                            self.prompt_root,
                            self.config,
                            self.registry,
                            &pair,
                            Some(crate::runner::PLANNER_ROLE),
                            Some(label),
                            &err,
                            &limit,
                        );
                        if let Some(usage) = outcome.cross_check.and_then(|p| p.usage) {
                            self.record("limit cross-check", &pair.model, usage);
                        }
                    }
                    if runner_cfg.max_usage_wait_secs == 0 {
                        // Never wait: only a fallback can save the call.
                        if self.choose().is_err() {
                            return Err(err.to_string());
                        }
                    }
                }
            }
        }
    }

    /// Dispatch and parse; a failed call or unusable output is tried once more.
    fn call_parsed<T>(
        &self,
        label: &str,
        prompt: &str,
        parse: impl Fn(&str) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut last = String::new();
        for attempt in 0..2 {
            if self.cancelled() {
                return Err("planning was cancelled".to_string());
            }
            if attempt == 1 {
                (self.progress)(PlanProgress::Retry {
                    subject: label.to_string(),
                    reason: last.clone(),
                });
            }
            match self
                .call(label, prompt.to_string())
                .and_then(|text| parse(&text))
            {
                Ok(value) => return Ok(value),
                Err(err) => last = err,
            }
        }
        Err(last)
    }
}

// ---------------------------------------------------------------------------------------------
// Stage results on disk (resume)
// ---------------------------------------------------------------------------------------------

/// Workspace-relative folder where plan generation keeps its stage results.
pub const PLAN_STAGE_REL_DIR: &str = ".prism/state/plan-gen";

fn stage_slug(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn save_stage<T: Serialize>(dir: Option<&Path>, name: &str, value: &T) {
    let Some(dir) = dir else { return };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let body = serde_json::to_string_pretty(value).map_err(std::io::Error::other)?;
        crate::fs_util::atomic_write(&dir.join(name), body.as_bytes())
    };
    if let Err(err) = write() {
        eprintln!("prism: could not keep the plan stage {name}: {err}");
    }
}

fn load_stage<T: serde::de::DeserializeOwned>(dir: Option<&Path>, name: &str) -> Option<T> {
    let raw = std::fs::read_to_string(dir?.join(name)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Options of [`generate_plan_with`].
pub struct PlanOptions<'a> {
    /// Workspace whose `.prism/prompts` templates and planner markdown are read. Missing files
    /// are populated from the factory defaults there.
    pub prompt_root: &'a Path,
    /// Where stage results (the outline, each capability area) are kept as generation proceeds.
    pub stage_dir: Option<&'a Path>,
    /// Continue from the stage results in `stage_dir` when they belong to the same request.
    pub resume: bool,
    /// Adapters for the planner's pair and its fallbacks; `None` uses the adapter passed to
    /// [`generate_plan_with`] for every harness.
    pub registry: Option<&'a dyn HarnessRegistry>,
    /// Set to stop planning: checked before each planner call and between the stages and areas,
    /// so a call already running finishes first. A stopped plan returns
    /// [`PlanGenError::Cancelled`].
    pub cancel: Option<&'a crate::clone::CancelFlag>,
}

fn parse_outline(text: &str) -> Result<Outline, String> {
    let value = extract_json_with_key(text, "epics")
        .ok_or_else(|| "the reply holds no JSON object with an `epics` list".to_string())?;
    let mut outline: Outline =
        serde_json::from_value(value).map_err(|e| format!("the outline JSON is invalid: {e}"))?;
    outline.architectural_layers = clean(&outline.architectural_layers);
    outline.output_layers = clean(&outline.output_layers);
    outline.gate_commands = clean(&outline.gate_commands);
    for epic in &mut outline.epics {
        epic.id = epic.id.trim().to_string();
        epic.milestone_id = epic.milestone_id.trim().to_string();
        epic.depends_on = clean(&epic.depends_on);
    }
    for milestone in &mut outline.milestones {
        milestone.id = milestone.id.trim().to_string();
    }
    if outline.spec_markdown.trim().is_empty() {
        return Err("`spec_markdown` is empty".into());
    }
    if outline.epics.is_empty() {
        return Err("`epics` is empty".into());
    }
    let mut seen = HashSet::new();
    for epic in &outline.epics {
        if epic.id.is_empty() || !seen.insert(epic.id.clone()) {
            return Err(format!(
                "epic IDs must be unique and non-empty (`{}`)",
                epic.id
            ));
        }
    }
    if outline.architectural_layers.is_empty() {
        return Err("`architectural_layers` is empty".into());
    }
    // A near-miss of one layer's name (case, a trailing parenthetical) is that layer. Anything
    // else is a lint finding the repair round fixes, never a reason to throw the outline away.
    outline.output_layers = outline
        .output_layers
        .iter()
        .map(|l| matching_layer(l, &outline.architectural_layers).unwrap_or_else(|| l.clone()))
        .collect();
    Ok(outline)
}

/// The one architectural layer `name` means: an exact match, else the only layer equal to it
/// once case and a trailing `(...)` are ignored.
fn matching_layer(name: &str, layers: &[String]) -> Option<String> {
    if layers.iter().any(|l| l == name) {
        return Some(name.to_string());
    }
    let key = |s: &str| {
        let s = s.trim();
        let s = match s.rfind(" (") {
            Some(i) if s.ends_with(')') => &s[..i],
            _ => s,
        };
        s.trim().to_lowercase()
    };
    let wanted = key(name);
    let mut found = layers.iter().filter(|l| key(l) == wanted);
    match (found.next(), found.next()) {
        (Some(only), None) => Some(only.clone()),
        _ => None,
    }
}

/// `output_layers` entries that are not architectural layers.
fn unknown_output_layers(outline: &Outline) -> Vec<String> {
    outline
        .output_layers
        .iter()
        .filter(|l| !outline.architectural_layers.contains(l))
        .cloned()
        .collect()
}

fn parse_epic_slices(text: &str) -> Result<Vec<SliceSpec>, String> {
    let value = extract_json_with_key(text, "slices")
        .ok_or_else(|| "the reply holds no JSON object with a `slices` list".to_string())?;
    let parsed: EpicSlices =
        serde_json::from_value(value).map_err(|e| format!("the slices JSON is invalid: {e}"))?;
    let mut slices = parsed.slices;
    let mut seen = HashSet::new();
    for (idx, slice) in slices.iter_mut().enumerate() {
        slice.key = slice.key.trim().to_string();
        if slice.key.is_empty() || !seen.insert(slice.key.clone()) {
            // Keys only have to be unique inside the epic; Rust assigns the real IDs.
            slice.key = format!("slice-{}", idx + 1);
            seen.insert(slice.key.clone());
        }
        slice.title = slice.title.trim().to_string();
        slice.acceptance_criteria = clean(&slice.acceptance_criteria);
        slice.owned_paths = clean(&slice.owned_paths);
        slice.layers_impacted = clean(&slice.layers_impacted);
        slice.depends_on = clean(&slice.depends_on);
        if slice.title.is_empty() {
            return Err(format!("slice `{}` has no title", slice.key));
        }
    }
    Ok(slices)
}

/// Make an outline usable whatever the repair round left: unknown references are dropped, every
/// epic has a milestone, and every later epic builds on the walking skeleton.
fn normalize_outline(outline: &mut Outline, warnings: &mut Vec<LintFinding>) {
    if outline.milestones.is_empty() {
        outline.milestones.push(OutlineMilestone {
            id: "m1".into(),
            version: "v0.1.0".into(),
            label: "First release".into(),
        });
    }
    let mut seen = HashSet::new();
    outline
        .milestones
        .retain(|m| !m.id.is_empty() && seen.insert(m.id.clone()));
    for (idx, milestone) in outline.milestones.iter_mut().enumerate() {
        if milestone.version.trim().is_empty() {
            milestone.version = format!("v0.{}.0", idx + 1);
        }
        if milestone.label.trim().is_empty() {
            milestone.label = milestone.id.clone();
        }
    }
    let milestone_ids: HashSet<String> = outline.milestones.iter().map(|m| m.id.clone()).collect();
    let epic_ids: HashSet<String> = outline.epics.iter().map(|e| e.id.clone()).collect();
    let first_epic = outline.epics[0].id.clone();
    let mut previous_milestone = outline.milestones[0].id.clone();
    for epic in &mut outline.epics {
        if !milestone_ids.contains(&epic.milestone_id) {
            epic.milestone_id = previous_milestone.clone();
        }
        previous_milestone = epic.milestone_id.clone();
        let own = epic.id.clone();
        epic.depends_on
            .retain(|d| d != &own && epic_ids.contains(d));
    }
    if epic_cycle(&outline.epics).is_some() {
        // Keep only dependencies on earlier epics: always acyclic.
        let order: HashMap<String, usize> = outline
            .epics
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.clone(), i))
            .collect();
        for (idx, epic) in outline.epics.iter_mut().enumerate() {
            epic.depends_on
                .retain(|d| order.get(d).is_some_and(|&j| j < idx));
        }
        warnings.push(LintFinding::new(
            "dependency_cycle",
            "plan",
            lint_text("dependency_cycle.3", &[]),
        ));
    }
    outline.epics[0].depends_on.clear();
    for epic in outline.epics.iter_mut().skip(1) {
        if epic.depends_on.is_empty() {
            epic.depends_on.push(first_epic.clone());
        }
    }
    if outline.domain_profile.trim().is_empty() {
        outline.domain_profile = "ui_ux_app".into();
    }
    // What the repair round left: unknown output layers are dropped, and with none left the
    // user-facing (last) architectural layer is the output layer.
    let unknown = unknown_output_layers(outline);
    if !unknown.is_empty() || outline.output_layers.is_empty() {
        let layers = outline.architectural_layers.clone();
        outline.output_layers.retain(|l| layers.contains(l));
        if outline.output_layers.is_empty() {
            if let Some(last) = layers.last() {
                outline.output_layers.push(last.clone());
            }
        }
        warnings.push(LintFinding::new(
            "unknown_output_layer",
            "plan",
            lint_text(
                "unknown_output_layer.2",
                &[("kept", outline.output_layers.join(" | "))],
            ),
        ));
    }
}

/// Make an epic's slices mergeable whatever the repair round left.
fn normalize_slices(outline: &Outline, epic: &OutlineEpic, slices: &mut [SliceSpec]) {
    let keys: HashSet<String> = slices.iter().map(|s| s.key.clone()).collect();
    let allowed: HashSet<&str> = epic.depends_on.iter().map(String::as_str).collect();
    for slice in slices.iter_mut() {
        // An existing project has its structure already: no skeleton slices.
        if outline.import && slice.ticket_kind() == TicketKind::Skeleton {
            slice.kind = TicketKind::Vertical.as_str().to_string();
        }
        slice
            .layers_impacted
            .retain(|l| outline.architectural_layers.contains(l));
        // Never entirely inside one layer (a skeleton spans the structure by itself): add the
        // user-facing layer, else the first other layer.
        if slice.ticket_kind() != TicketKind::Skeleton {
            let mut seen: HashSet<String> = HashSet::new();
            slice.layers_impacted.retain(|l| seen.insert(l.clone()));
            if slice.layers_impacted.len() < 2 {
                let extra = outline
                    .output_layers
                    .iter()
                    .chain(outline.architectural_layers.iter())
                    .find(|l| !slice.layers_impacted.contains(l))
                    .cloned();
                if let Some(layer) = extra {
                    slice.layers_impacted.push(layer);
                }
            }
        }
        let own = slice.key.clone();
        slice.depends_on.retain(|d| match split_epic_ref(d) {
            Some(other) => allowed.contains(other),
            None => d != &own && keys.contains(d),
        });
    }
    if slice_waves(slices).is_none() {
        let order: HashMap<String, usize> = slices
            .iter()
            .enumerate()
            .map(|(i, s)| (s.key.clone(), i))
            .collect();
        for (idx, slice) in slices.iter_mut().enumerate() {
            slice
                .depends_on
                .retain(|d| split_epic_ref(d).is_some() || order.get(d).is_some_and(|&j| j < idx));
        }
    }
}

fn slugify(text: &str) -> String {
    let mut out = String::new();
    for ch in text.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "new-project".into()
    } else {
        trimmed
    }
}

struct Merged {
    dag: TicketDag,
    epics: Vec<EpicSummary>,
    paths_not_applicable: HashSet<String>,
}

/// Assign global ticket IDs, resolve dependencies and build the DAG.
fn merge_plan(
    req: &PlanRequest,
    outline: &Outline,
    per_epic: &[Vec<SliceSpec>],
    execution_model: &str,
) -> Merged {
    let total: usize = per_epic.iter().map(Vec::len).sum();
    let width = total.to_string().len().max(2);
    let mut next = 0usize;
    let mut ids: Vec<Vec<String>> = Vec::with_capacity(per_epic.len());
    for slices in per_epic {
        ids.push(
            slices
                .iter()
                .map(|_| {
                    next += 1;
                    format!("T{next:0width$}")
                })
                .collect(),
        );
    }
    let epic_index: HashMap<&str, usize> = outline
        .epics
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();
    // An epic is finished when its leaf slices (those no other slice of the epic depends on) are.
    let leaves: Vec<Vec<String>> = per_epic
        .iter()
        .enumerate()
        .map(|(e, slices)| {
            let depended: HashSet<&str> = slices
                .iter()
                .flat_map(|s| s.depends_on.iter().map(String::as_str))
                .collect();
            slices
                .iter()
                .enumerate()
                .filter(|(_, s)| !depended.contains(s.key.as_str()))
                .map(|(i, _)| ids[e][i].clone())
                .collect()
        })
        .collect();

    // The components of each area: what `epic:<id>` means in an `integrates` list.
    let components: Vec<Vec<String>> = per_epic
        .iter()
        .enumerate()
        .map(|(e, slices)| {
            slices
                .iter()
                .enumerate()
                .filter(|(_, s)| s.ticket_kind() == TicketKind::Component)
                .map(|(i, _)| ids[e][i].clone())
                .collect()
        })
        .collect();
    let mut tickets = Vec::with_capacity(total);
    let mut paths_not_applicable = HashSet::new();
    let mut epics = Vec::with_capacity(outline.epics.len());
    for (e, epic) in outline.epics.iter().enumerate() {
        let slices = &per_epic[e];
        let key_to_id: HashMap<&str, &str> = slices
            .iter()
            .enumerate()
            .map(|(i, s)| (s.key.as_str(), ids[e][i].as_str()))
            .collect();
        for (i, slice) in slices.iter().enumerate() {
            let mut depends_on: Vec<String> = Vec::new();
            let mut push = |id: &str| {
                if !depends_on.iter().any(|d| d == id) {
                    depends_on.push(id.to_string());
                }
            };
            for dep in &slice.depends_on {
                match split_epic_ref(dep) {
                    Some(other) => {
                        if let Some(&o) = epic_index.get(other) {
                            for leaf in &leaves[o] {
                                push(leaf);
                            }
                        }
                    }
                    None => {
                        if let Some(id) = key_to_id.get(dep.as_str()) {
                            push(id);
                        }
                    }
                }
            }
            // A root slice that names no dependency at all inherits its epic's: the outline's
            // ordering of capability areas always holds.
            if slice.depends_on.is_empty() {
                for other in &epic.depends_on {
                    if let Some(&o) = epic_index.get(other.as_str()) {
                        for leaf in &leaves[o] {
                            push(leaf);
                        }
                    }
                }
            }
            let id = ids[e][i].clone();
            let mut integrates: Vec<String> = Vec::new();
            if slice.ticket_kind() == TicketKind::Integration {
                for item in &slice.integrates {
                    let found: Vec<String> = match split_epic_ref(item) {
                        Some(other) => epic_index
                            .get(other)
                            .map(|&o| components[o].clone())
                            .unwrap_or_default(),
                        None => key_to_id
                            .get(item.trim())
                            .map(|id| vec![id.to_string()])
                            .unwrap_or_default(),
                    };
                    for f in found {
                        if f != id && !integrates.contains(&f) {
                            integrates.push(f);
                        }
                    }
                }
            }
            if slice.owned_paths.is_empty()
                && slice
                    .no_owned_paths_reason
                    .as_deref()
                    .is_some_and(|r| !r.trim().is_empty())
            {
                paths_not_applicable.insert(id.clone());
            }
            tickets.push(Ticket {
                scope: None,
                flow: slice
                    .flow
                    .as_deref()
                    .map(str::trim)
                    .filter(|f| !f.is_empty())
                    .map(str::to_string),
                domain: None,
                prompt_flags: clean(&slice.prompt_flags)
                    .into_iter()
                    .filter(|f| f != "nav")
                    .collect(),
                id: id.clone(),
                title: slice.title.clone(),
                description: slice.description.trim().to_string(),
                status: TicketStatus::Queued,
                depends_on,
                layers_impacted: slice.layers_impacted.clone(),
                // Set to the implementation machine's first state when the project is written.
                implementation_state: String::new(),
                model_assignment: ModelAssignment {
                    model: execution_model.to_string(),
                    rationale: format!(
                        "Slice sized for the fast model; part of {} ({}).",
                        epic.id,
                        epic.title.trim()
                    ),
                    user_override: false,
                    context_tokens: 0,
                },
                worktree_branch: Some(TicketDag::worktree_branch_for(&id)),
                milestone_id: Some(epic.milestone_id.clone()),
                assignee: Assignee::Model,
                acceptance_criteria: slice.acceptance_criteria.clone(),
                owned_paths: slice.owned_paths.clone(),
                gate_commands: clean(&slice.gate_commands),
                requires: clean(&slice.requires),
                kind: slice.ticket_kind(),
                integrates,
            });
        }
        epics.push(EpicSummary {
            id: epic.id.clone(),
            title: epic.title.trim().to_string(),
            scope: epic.scope.trim().to_string(),
            milestone_id: epic.milestone_id.clone(),
            depends_on: epic.depends_on.clone(),
            ticket_ids: ids[e].clone(),
        });
    }

    let milestones = outline
        .milestones
        .iter()
        .map(|m| ReleaseMilestone {
            scope: None,
            id: m.id.clone(),
            version: m.version.clone(),
            label: m.label.clone(),
            required_tickets: tickets
                .iter()
                .filter(|t| t.milestone_id.as_deref() == Some(m.id.as_str()))
                .map(|t| t.id.clone())
                .collect(),
            vision_e2e_passed: false,
            stable_git_tag: None,
            standup_review_artifact: None,
        })
        .filter(|m| !m.required_tickets.is_empty())
        .collect();

    let project_name = if req.project_name.trim().is_empty() {
        "Untitled Project".to_string()
    } else {
        req.project_name.trim().to_string()
    };
    Merged {
        dag: TicketDag {
            project_id: if outline.project_id.trim().is_empty() {
                slugify(&project_name)
            } else {
                slugify(&outline.project_id)
            },
            project_name,
            project_summary: outline.project_summary.trim().to_string(),
            domain_profile: Some(outline.domain_profile.trim().to_string()),
            architectural_layers: outline.architectural_layers.clone(),
            output_layers: outline.output_layers.clone(),
            tickets,
            milestones,
            conventions: outline.conventions.clone(),
            prerequisites: outline
                .prerequisites
                .iter()
                .filter(|p| !p.name.trim().is_empty())
                .cloned()
                .collect(),
            setup_commands: clean(&outline.setup_commands),
            ignore_patterns: clean_ignore_patterns(&outline.ignore_patterns),
            scaffold: outline.scaffold_choice.clone(),
        },
        epics,
        paths_not_applicable,
    }
}

/// Apply a merge-repair patch. Each part is taken only when it leaves a valid plan.
fn apply_merge_patch(dag: &mut TicketDag, patch: MergePatch, warnings: &mut Vec<LintFinding>) {
    for edit in patch.slices {
        let ticket = edit.ticket.trim().to_string();
        let known: HashSet<String> = dag.tickets.iter().map(|t| t.id.clone()).collect();
        let valid_ids = |ids: &Option<Vec<String>>| {
            ids.as_ref().is_none_or(|v| {
                v.iter()
                    .all(|id| known.contains(id.trim()) && id.trim() != ticket)
            })
        };
        if !known.contains(&ticket) || !valid_ids(&edit.depends_on) || !valid_ids(&edit.integrates)
        {
            warnings.push(LintFinding::new(
                "repair_rejected",
                ticket.clone(),
                lint_text("repair_rejected.5", &[("ticket", ticket.to_string())]),
            ));
            continue;
        }
        let mut candidate = dag.clone();
        if let Some(t) = candidate.tickets.iter_mut().find(|t| t.id == ticket) {
            if let Some(kind) = &edit.kind {
                t.kind = TicketKind::from_word(kind);
            }
            if let Some(paths) = &edit.owned_paths {
                t.owned_paths = clean(paths);
            }
            if let Some(deps) = &edit.depends_on {
                t.depends_on = clean(deps);
            }
            if let Some(items) = &edit.integrates {
                t.integrates = clean(items);
            }
        }
        if candidate.compute_parallel_waves().is_ok() {
            *dag = candidate;
        } else {
            warnings.push(LintFinding::new(
                "repair_rejected",
                ticket.clone(),
                lint_text("repair_rejected.5", &[("ticket", ticket.to_string())]),
            ));
        }
    }
    for dep in patch.add_dependencies {
        let (ticket, on) = (
            dep.ticket.trim().to_string(),
            dep.depends_on.trim().to_string(),
        );
        let known = |id: &str| dag.tickets.iter().any(|t| t.id == id);
        if ticket == on || !known(&ticket) || !known(&on) {
            warnings.push(LintFinding::new(
                "repair_rejected",
                ticket.clone(),
                lint_text(
                    "repair_rejected",
                    &[("ticket", ticket.to_string()), ("on", on.to_string())],
                ),
            ));
            continue;
        }
        let mut candidate = dag.clone();
        if let Some(t) = candidate.tickets.iter_mut().find(|t| t.id == ticket) {
            if !t.depends_on.contains(&on) {
                t.depends_on.push(on.clone());
            }
        }
        if candidate.compute_parallel_waves().is_ok() {
            *dag = candidate;
        } else {
            warnings.push(LintFinding::new(
                "repair_rejected",
                ticket.clone(),
                lint_text(
                    "repair_rejected.2",
                    &[("ticket", ticket.to_string()), ("on", on.to_string())],
                ),
            ));
        }
    }
    if patch.milestones.is_empty() {
        return;
    }
    let all: HashSet<&str> = dag.tickets.iter().map(|t| t.id.as_str()).collect();
    let mut assigned: HashMap<String, String> = HashMap::new();
    let mut ids = HashSet::new();
    let mut valid = true;
    for milestone in &patch.milestones {
        if milestone.id.trim().is_empty() || !ids.insert(milestone.id.trim().to_string()) {
            valid = false;
        }
        for ticket in &milestone.tickets {
            if !all.contains(ticket.trim())
                || assigned
                    .insert(ticket.trim().to_string(), milestone.id.trim().to_string())
                    .is_some()
            {
                valid = false;
            }
        }
    }
    if !valid || assigned.len() != all.len() {
        warnings.push(LintFinding::new(
            "repair_rejected",
            "plan",
            lint_text("repair_rejected.3", &[]),
        ));
        return;
    }
    for ticket in &mut dag.tickets {
        ticket.milestone_id = assigned.get(&ticket.id).cloned();
    }
    dag.milestones = patch
        .milestones
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.tickets.is_empty())
        .map(|(idx, m)| ReleaseMilestone {
            scope: None,
            id: m.id.trim().to_string(),
            version: if m.version.trim().is_empty() {
                format!("v0.{}.0", idx + 1)
            } else {
                m.version.trim().to_string()
            },
            label: if m.label.trim().is_empty() {
                m.id.trim().to_string()
            } else {
                m.label.trim().to_string()
            },
            required_tickets: dag
                .tickets
                .iter()
                .filter(|t| t.milestone_id.as_deref() == Some(m.id.trim()))
                .map(|t| t.id.clone())
                .collect(),
            vision_e2e_passed: false,
            stable_git_tag: None,
            standup_review_artifact: None,
        })
        .collect();
}

/// Model the planner calls run on and the model assigned to the slices.
pub fn resolve_plan_models(config: &PrismConfig, req: &PlanRequest) -> (String, String) {
    let planning = if req.planning_model.trim().is_empty() {
        // Role `planner`: `[roles.planner].model`, else the `planning` alias.
        crate::runner::planner_agent(config).pair.model
    } else {
        config.resolve_model_alias(req.planning_model.trim())
    };
    let execution = if req.execution_model.trim().is_empty() {
        let fast = config.resolve_model_alias("fast");
        if fast == "fast" || fast.trim().is_empty() {
            config.resolve_model_alias(&config.planning.default_execution_model)
        } else {
            fast
        }
    } else {
        config.resolve_model_alias(req.execution_model.trim())
    };
    (planning, execution)
}

/// Generate a plan for `req` with the planning model.
///
/// `working_dir` is where the planner CLI runs (an empty scratch directory is best: the planner
/// must not read or change an unrelated project). `max_parallel` bounds the concurrent epic
/// decomposition calls. `progress` is called from worker threads as stages complete. Prompt
/// templates are read from (and, when missing, populated in) `working_dir`; callers with a
/// workspace use [`generate_plan_with`].
pub fn generate_plan<A>(
    config: &PrismConfig,
    adapter: &A,
    req: &PlanRequest,
    working_dir: &Path,
    max_parallel: usize,
    progress: &(dyn Fn(PlanProgress) + Sync),
) -> Result<GeneratedPlan, PlanGenError>
where
    A: HarnessAdapter + Sync,
{
    generate_plan_with(
        config,
        adapter,
        req,
        working_dir,
        max_parallel,
        progress,
        &PlanOptions {
            prompt_root: working_dir,
            stage_dir: None,
            resume: false,
            registry: None,
            cancel: None,
        },
    )
}

/// [`generate_plan`] with the workspace whose prompts are used, stage results kept on disk so a
/// failed capability area does not lose the plan, and usage limits handled as in a run.
pub fn generate_plan_with<A>(
    config: &PrismConfig,
    adapter: &A,
    req: &PlanRequest,
    working_dir: &Path,
    max_parallel: usize,
    progress: &(dyn Fn(PlanProgress) + Sync),
    options: &PlanOptions<'_>,
) -> Result<GeneratedPlan, PlanGenError>
where
    A: HarnessAdapter + Sync,
{
    if req.core_workflows.trim().is_empty()
        && req.target_user.trim().is_empty()
        && req.import_root.is_none()
    {
        return Err(PlanGenError::EmptyBrief);
    }
    crate::prompts::ensure_files(options.prompt_root);
    crate::design::ensure_files(options.prompt_root);
    // Lint findings are worded by the workspace's `plan/lint-messages.md` (this thread and the
    // area workers below).
    crate::prompts::with_root(options.prompt_root, || {
        generate_plan_scoped(
            config,
            adapter,
            req,
            working_dir,
            max_parallel,
            progress,
            options,
        )
    })
}

fn generate_plan_scoped<A>(
    config: &PrismConfig,
    adapter: &A,
    req: &PlanRequest,
    working_dir: &Path,
    max_parallel: usize,
    progress: &(dyn Fn(PlanProgress) + Sync),
    options: &PlanOptions<'_>,
) -> Result<GeneratedPlan, PlanGenError>
where
    A: HarnessAdapter + Sync,
{
    let mut source = PromptSource::load(options.prompt_root, config);
    // An import is planned from what the folder says about itself (no agent reads it).
    let dossier: Option<crate::import::Dossier> = match req.import_root.as_deref() {
        Some(root) => Some(
            crate::import::scan_with(
                Path::new(root),
                &crate::import::scan_options_for(
                    Path::new(root),
                    &req.import_paths,
                    req.import_scope.as_deref(),
                )
                .map_err(PlanGenError::Other)?,
            )
            .map_err(PlanGenError::Other)?,
        ),
        None => None,
    };
    source.import = dossier.clone();
    let (planning_model, execution_model) = resolve_plan_models(config, req);
    let single = SingleAdapterRegistry(adapter);
    let registry: &dyn HarnessRegistry = options.registry.unwrap_or(&single);
    let mut agent = crate::runner::planner_agent(config);
    agent.pair.model = planning_model.clone();
    let caller = Caller {
        config,
        registry,
        agent,
        prompt_root: options.prompt_root,
        working_dir,
        calls: Mutex::new(Vec::new()),
        exhausted: Mutex::new(Vec::new()),
        progress,
        cancel: options.cancel,
    };
    // Stage results on disk belong to one request; another request starts over.
    let stage_dir = options.stage_dir;
    let same_request = options.resume
        && load_stage::<PlanRequest>(stage_dir, "request.json").as_ref() == Some(req);
    if !same_request {
        if let Some(dir) = stage_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        save_stage(stage_dir, "request.json", req);
    }
    let resumed_outline: Option<Outline> = same_request
        .then(|| load_stage(stage_dir, "outline.json"))
        .flatten();
    let mut warnings: Vec<LintFinding> = Vec::new();
    // The outline's own problems, and for an import the ones about the existing project.
    let lint_all = |outline: &Outline| -> Vec<LintFinding> {
        let mut findings = lint_outline(outline, &source.root, &req.project_name);
        if let Some(dossier) = &dossier {
            findings.extend(lint_import_outline(outline, dossier));
        }
        findings
    };
    let with_import = |mut outline: Outline| -> Outline {
        if let Some(dossier) = &dossier {
            apply_import_facts(&mut outline, dossier);
        }
        outline
    };

    let domain_map = crate::domains::DomainMap::build(&source.root, config);
    let cancelled = || options.cancel.is_some_and(|c| c.is_cancelled());
    if cancelled() {
        return Err(PlanGenError::Cancelled);
    }
    // Stage 1: specification and outline (reused when resuming).
    let mut outline = match resumed_outline {
        Some(outline) => {
            progress(PlanProgress::Resumed {
                what: "outline".into(),
            });
            with_import(outline)
        }
        None => {
            progress(PlanProgress::OutlineStarted {
                model: planning_model.clone(),
            });
            let outline_prompt = render_outline_prompt(&source, req, None);
            let mut outline = with_import(
                caller
                    .call_parsed("outline", &outline_prompt, parse_outline)
                    .map_err(|e| {
                        if cancelled() {
                            PlanGenError::Cancelled
                        } else {
                            PlanGenError::Outline(e)
                        }
                    })?,
            );
            if cancelled() {
                return Err(PlanGenError::Cancelled);
            }
            let findings = lint_all(&outline);
            if !findings.is_empty() {
                progress(PlanProgress::Repair {
                    subject: "the outline".into(),
                    findings: findings.len(),
                });
                let previous = serde_json::to_string_pretty(&outline).unwrap_or_default();
                let repair_prompt =
                    render_outline_prompt(&source, req, Some((&findings, &previous)));
                // One repair round; an unusable repair keeps the first answer.
                if let Ok(repaired) = caller
                    .call("outline (repair)", repair_prompt)
                    .and_then(|text| parse_outline(&text))
                {
                    outline = with_import(repaired);
                }
                warnings.extend(lint_all(&outline));
            }
            save_stage(stage_dir, "outline.json", &outline);
            outline
        }
    };
    normalize_outline(&mut outline, &mut warnings);
    inherit_scaffold(&mut outline, &source.root, &req.project_name, &mut warnings);
    progress(PlanProgress::OutlineReady {
        epics: outline.epics.len(),
        milestones: outline.milestones.len(),
    });

    // Stage 2: one planner call per epic, bounded parallelism.
    let total = outline.epics.len();
    let next = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    type EpicResult = Result<(Vec<SliceSpec>, Vec<LintFinding>), String>;
    let results: Mutex<Vec<Option<EpicResult>>> = Mutex::new((0..total).map(|_| None).collect());
    let workers = max_parallel.clamp(1, total.max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                crate::prompts::with_root(options.prompt_root, || loop {
                    let idx = next.fetch_add(1, Ordering::SeqCst);
                    if idx >= total || cancelled() || crate::process_util::shutdown_requested() {
                        break;
                    }
                    let epic = &outline.epics[idx];
                    progress(PlanProgress::EpicStarted {
                        index: idx + 1,
                        total,
                        epic_id: epic.id.clone(),
                        title: epic.title.trim().to_string(),
                    });
                    let label = format!("epic:{}", epic.id);
                    let stage_file = format!("area-{}.json", stage_slug(&epic.id));
                    // A capability area that was already decomposed for this request is reused.
                    if let Some(slices) = same_request
                        .then(|| load_stage::<Vec<SliceSpec>>(stage_dir, &stage_file))
                        .flatten()
                        .filter(|slices| !slices.is_empty())
                    {
                        progress(PlanProgress::Resumed {
                            what: format!("area {}", epic.id),
                        });
                        completed.fetch_add(1, Ordering::SeqCst);
                        results.lock().unwrap_or_else(|e| e.into_inner())[idx] =
                            Some(Ok((slices, Vec::new())));
                        continue;
                    }
                    let prompt = render_epic_prompt(&source, req, &outline, idx, None);
                    let result: EpicResult = caller
                        .call_parsed(&label, &prompt, parse_epic_slices)
                        .map(|mut slices| {
                            let (soft, findings): (Vec<LintFinding>, Vec<LintFinding>) =
                                lint_epic(&source.root, &outline, epic, &slices, &domain_map)
                                    .into_iter()
                                    .partition(|f| f.code == "not_vertical");
                            // Preferences are reported but never cause a repair round.
                            let mut remaining = soft;
                            if !findings.is_empty() {
                                progress(PlanProgress::Repair {
                                    subject: format!("area {}", epic.id),
                                    findings: findings.len(),
                                });
                                let previous = serde_json::to_string_pretty(&EpicSlices {
                                    slices: slices.clone(),
                                })
                                .unwrap_or_default();
                                let repair_prompt = render_epic_prompt(
                                    &source,
                                    req,
                                    &outline,
                                    idx,
                                    Some((&findings, &previous)),
                                );
                                if let Ok(repaired) = caller
                                    .call(&format!("{label} (repair)"), repair_prompt)
                                    .and_then(|text| parse_epic_slices(&text))
                                {
                                    if !repaired.is_empty() {
                                        slices = repaired;
                                    }
                                }
                                // Structural leftovers are fixed deterministically below; they
                                // are still reported.
                                remaining =
                                    lint_epic(&source.root, &outline, epic, &slices, &domain_map)
                                        .into_iter()
                                        .filter(|f| {
                                            matches!(
                                                f.code.as_str(),
                                                "unknown_layer"
                                                    | "single_layer"
                                                    | "not_vertical"
                                                    | "unknown_dependency"
                                                    | "dependency_cycle"
                                                    | "no_slices"
                                                    | "scaffold_test_conflict"
                                            )
                                        })
                                        .collect();
                            }
                            normalize_slices(&outline, epic, &mut slices);
                            (slices, remaining)
                        })
                        .and_then(|(slices, remaining)| {
                            if slices.is_empty() {
                                Err("the planner returned no slices".to_string())
                            } else {
                                Ok((slices, remaining))
                            }
                        });
                    let done = completed.fetch_add(1, Ordering::SeqCst) + 1;
                    if let Ok((slices, _)) = &result {
                        save_stage(stage_dir, &stage_file, slices);
                        progress(PlanProgress::EpicDone {
                            completed: done,
                            total,
                            epic_id: epic.id.clone(),
                            slices: slices.len(),
                        });
                    }
                    results.lock().unwrap_or_else(|e| e.into_inner())[idx] = Some(result);
                })
            });
        }
    });

    if cancelled() {
        return Err(PlanGenError::Cancelled);
    }
    let mut per_epic: Vec<Vec<SliceSpec>> = Vec::with_capacity(total);
    let mut failed: Vec<String> = Vec::new();
    for (idx, result) in results
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .enumerate()
    {
        let epic = &outline.epics[idx];
        match result {
            Some(Ok((slices, remaining))) => {
                warnings.extend(remaining);
                per_epic.push(slices);
            }
            Some(Err(err)) => {
                failed.push(format!("{} ({}): {err}", epic.id, epic.title.trim()));
                per_epic.push(Vec::new());
            }
            None => {
                failed.push(format!("{} ({}): interrupted", epic.id, epic.title.trim()));
                per_epic.push(Vec::new());
            }
        }
    }
    if !failed.is_empty() {
        return Err(PlanGenError::Epics(failed));
    }

    // Stage 3: merge, validate, lint, one repair round for what only shows after the merge.
    let Merged {
        mut dag,
        epics,
        paths_not_applicable,
    } = merge_plan(req, &outline, &per_epic, &execution_model);
    dag.validate()?;
    // The file globs decide each ticket's domain and flow; a ticket that spans domains, or names
    // a flow that is not configured, is rejected.
    domain_map
        .assign(&mut dag)
        .map_err(|problems| PlanGenError::Other(problems.join("; ")))?;
    let findings = lint_plan_with(
        &dag,
        &outline.gate_commands,
        &paths_not_applicable,
        config.planning.max_critical_path_ratio,
    );
    let repairable: Vec<LintFinding> = findings
        .iter()
        .filter(|f| {
            matches!(
                f.code.as_str(),
                "overlapping_owned_paths"
                    | "milestone_too_large"
                    | "shared_file_unordered"
                    | "shared_file_not_owned"
                    | "shared_file_hot_spot"
                    | "integration_missing_component"
                    | "critical_path_too_long"
                    | "no_dependencies_overlapping"
            )
        })
        .cloned()
        .collect();
    if cancelled() {
        return Err(PlanGenError::Cancelled);
    }
    if !repairable.is_empty() {
        progress(PlanProgress::Repair {
            subject: "the merged plan".into(),
            findings: repairable.len(),
        });
        let prompt = render_merge_repair_prompt(&source, &dag, &epics, &repairable);
        match caller.call("merge (repair)", prompt).and_then(|text| {
            let value = extract_json_with_key(&text, "add_dependencies")
                .or_else(|| extract_json_with_key(&text, "milestones"))
                .or_else(|| extract_json_with_key(&text, "slices"))
                .ok_or_else(|| "the reply holds no repair JSON".to_string())?;
            serde_json::from_value::<MergePatch>(value).map_err(|e| e.to_string())
        }) {
            Ok(patch) => apply_merge_patch(&mut dag, patch, &mut warnings),
            Err(err) => warnings.push(LintFinding::new(
                "repair_rejected",
                "plan",
                lint_text("repair_rejected.4", &[("err", err.to_string())]),
            )),
        }
        dag.validate()?;
    }
    for finding in lint_plan_with(
        &dag,
        &outline.gate_commands,
        &paths_not_applicable,
        config.planning.max_critical_path_ratio,
    ) {
        if !warnings.contains(&finding) {
            warnings.push(finding);
        }
    }

    // The specification always states the stack and why.
    let mut spec = outline.spec_markdown.trim().to_string();
    let has_stack_section = spec.lines().any(|line| {
        line.trim_start().starts_with('#') && line.to_ascii_lowercase().contains("stack")
    });
    let stack_given =
        !outline.stack.trim().is_empty() || !outline.stack_justification.trim().is_empty();
    if !has_stack_section && stack_given {
        spec.push_str(
            crate::prompts::render(
                &source.root,
                "plan/spec-stack",
                &PromptData::new()
                    .set("stack", outline.stack.trim())
                    .set("stack_justification", outline.stack_justification.trim()),
            )
            .trim_end(),
        );
    }
    // ... and the layout every capability area was given.
    let has_conventions_section = spec.lines().any(|line| {
        line.trim_start().starts_with('#') && line.to_ascii_lowercase().contains("convention")
    });
    if !has_conventions_section && !outline.conventions.is_empty() {
        spec.push_str(
            crate::prompts::render(
                &source.root,
                "plan/spec-conventions",
                &conventions_data(PromptData::new(), &outline.conventions),
            )
            .trim_end(),
        );
    }
    // ... and the scaffold the project starts from.
    if let Some(choice) = &dag.scaffold {
        if let Ok(scaffold) = crate::scaffold::load(&source.root, &choice.id) {
            spec.push_str(
                crate::prompts::render(
                    &source.root,
                    "plan/spec-scaffold",
                    &PromptData::new()
                        .set("scaffold_id", scaffold.spec.id.clone())
                        .set("scaffold_name", scaffold.spec.name.clone())
                        .set("scaffold_guide", {
                            crate::scaffold::resolve_choice(&scaffold, choice)
                                .and_then(|params| {
                                    crate::scaffold::render_guide(&scaffold, &params)
                                })
                                .map(|text| text.trim().to_string())
                                .unwrap_or_default()
                        })
                        .set(
                            "scaffold_registration",
                            dag.conventions.registration_points.join(", "),
                        ),
                )
                .trim_end(),
            );
        }
    }
    // ... and the UI guide a graphical app follows.
    let has_design_section = spec.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with('#')
            && line
                .trim_start_matches('#')
                .trim()
                .eq_ignore_ascii_case("design")
    });
    let design = source
        .design
        .for_profile(dag.resolved_domain_profile())
        .with_planned_guide(&dag.conventions.ui_guide);
    if !has_design_section && !design.guide.is_empty() {
        spec.push_str(
            crate::prompts::render(
                &source.root,
                "plan/spec-design",
                &design.apply(PromptData::new()),
            )
            .trim_end(),
        );
    }
    spec.push('\n');

    progress(PlanProgress::Merged {
        slices: dag.tickets.len(),
        milestones: dag.milestones.len(),
        warnings: warnings.len(),
    });
    let summary = format!(
        "Planned {} slice(s) in {} milestone(s) from {} capability area(s){}.",
        dag.tickets.len(),
        dag.milestones.len(),
        epics.len(),
        if warnings.is_empty() {
            String::new()
        } else {
            format!(", with {} warning(s)", warnings.len())
        }
    );
    // The cost: a deterministic estimate from the plan, then the planner's judgement of it. With
    // cost tracking and limits off (`[budget] enabled = false`) this whole step is skipped: no
    // estimate, no planner call, no proposed cap, no prices read.
    if cancelled() {
        return Err(PlanGenError::Cancelled);
    }
    let (budget, estimate) = if config.budget_enabled() {
        let defaults = crate::budget::Defaults::load(&source.root);
        // Prices from the cache only: planning never waits for the network (the app and the
        // CLI refresh the cache before they plan).
        let prices = crate::pricing::PriceBook::load(
            &source.root,
            config,
            crate::pricing::Refresh::CacheOnly,
            &crate::pricing::Env::for_user(),
        );
        let estimate = crate::budget::baseline_estimate_priced(
            &source.root,
            &dag,
            &defaults,
            Some(epics.len()),
            Some(config),
            Some(&prices),
        );
        let budget_prompt = render_budget_prompt(&source, &dag, &outline, &estimate, &warnings);
        let reply = caller
            .call("budget", budget_prompt)
            .ok()
            .and_then(|text| extract_json_with_key(&text, "budget"));
        let budget = crate::budget::resolve_proposal(
            &estimate,
            &defaults,
            reply.as_ref().and_then(|v| v.get("budget")),
        );
        (Some(budget), Some(estimate))
    } else {
        (None, None)
    };
    let planning_calls = caller.calls.into_inner().unwrap_or_else(|e| e.into_inner());
    Ok(GeneratedPlan {
        proposals: crate::decisions::Proposals::from_planner(
            &outline.verification_checks,
            &outline.edge_case_questions,
        ),
        spec_record: crate::decisions::SpecRecord {
            clarifications: req.clarifications.clone(),
            ..Default::default()
        },
        budget,
        budget_estimate: estimate,
        model: planning_model,
        harness: adapter.name().to_string(),
        setup_commands: dag.setup_commands.clone(),
        prerequisites: dag.prerequisites.clone(),
        conventions: dag.conventions.clone(),
        stats: dag.plan_stats(),
        scaffold: dag.scaffold.clone(),
        summary,
        prd_markdown: spec,
        stack: outline.stack.trim().to_string(),
        stack_justification: outline.stack_justification.trim().to_string(),
        dag,
        qa_required_commands: outline.gate_commands.clone(),
        launch_config: outline.launch_config.clone(),
        epics,
        warnings,
        planning_calls,
    })
}

// ---------------------------------------------------------------------------------------------
// The person's decisions: checks, edge cases and sharper answers
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
struct CriteriaPatchItem {
    #[serde(default)]
    ticket: String,
    #[serde(default)]
    criteria: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct CriteriaPatch {
    #[serde(default)]
    ticket_criteria: Vec<CriteriaPatchItem>,
}

/// `spec` without the section titled `heading` (up to the next heading of its level or higher).
fn without_section(spec: &str, heading: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut skipping = false;
    for line in spec.lines() {
        let trimmed = line.trim_start();
        let is_heading = trimmed.starts_with("# ") || trimmed.starts_with("## ");
        if is_heading {
            skipping = trimmed
                .trim_start_matches('#')
                .trim()
                .eq_ignore_ascii_case(heading);
        }
        if !skipping {
            out.push(line);
        }
    }
    out.join("\n")
}

/// The rendered specification section "Decisions and edge cases" (`plan/spec-decisions.md`).
fn render_decisions_section(root: &Path, record: &crate::decisions::SpecRecord) -> String {
    crate::prompts::render(
        root,
        "plan/spec-decisions",
        &PromptData::new().rows(
            "decisions",
            record
                .decisions
                .iter()
                .map(|d| {
                    crate::prompts::row([
                        ("question", d.question.clone()),
                        ("choice", d.choice.clone()),
                        ("user_decided", d.user_decided.to_string()),
                        ("decided_by", d.decided_by.clone()),
                    ])
                })
                .collect(),
        ),
    )
    .trim_end()
    .to_string()
}

/// `spec` with only its section "Decisions and edge cases" replaced by the record's decisions.
pub(crate) fn spec_with_decision_section(
    root: &Path,
    spec: &str,
    record: &crate::decisions::SpecRecord,
) -> String {
    let mut text = without_section(spec, "Decisions and edge cases")
        .trim_end()
        .to_string();
    if !record.decisions.is_empty() {
        text.push_str(&render_decisions_section(root, record));
    }
    text.push('\n');
    text
}

/// Put the specification sections "How we'll know it works" and "Decisions and edge cases" (from
/// `plan/spec-checks.md` and `plan/spec-decisions.md`) into `spec`, replacing earlier ones.
fn spec_with_decisions(root: &Path, spec: &str, record: &crate::decisions::SpecRecord) -> String {
    let mut text = without_section(spec, "How we'll know it works");
    text = without_section(&text, "Decisions and edge cases")
        .trim_end()
        .to_string();
    if !record.checks.is_empty() {
        text.push_str(
            crate::prompts::render(
                root,
                "plan/spec-checks",
                &PromptData::new().rows(
                    "checks",
                    record
                        .checks
                        .iter()
                        .map(|c| {
                            crate::prompts::row([
                                ("text", c.text.clone()),
                                (
                                    "source",
                                    match c.source {
                                        crate::decisions::CheckSource::UserConfirmed => {
                                            "user-confirmed"
                                        }
                                        crate::decisions::CheckSource::AgentProposed => {
                                            "agent-proposed"
                                        }
                                    }
                                    .to_string(),
                                ),
                                (
                                    "user_will_verify",
                                    if c.user_will_verify { "true" } else { "" }.to_string(),
                                ),
                            ])
                        })
                        .collect(),
                ),
            )
            .trim_end(),
        );
    }
    if !record.decisions.is_empty() {
        text.push_str(&render_decisions_section(root, record));
    }
    text.push('\n');
    text
}

fn render_decisions_prompt(
    source: &PromptSource,
    dag: &TicketDag,
    decisions: &crate::decisions::PlanDecisions,
) -> String {
    let data = PromptData::new()
        .set("planner_guidance", source.guidance.clone())
        .set("project_summary", dag.summary_for_prompts().to_string())
        .rows(
            "checks",
            decisions
                .checks
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    crate::prompts::row([("n", (i + 1).to_string()), ("text", c.text.clone())])
                })
                .collect(),
        )
        .rows(
            "decisions",
            decisions
                .decisions
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    crate::prompts::row([
                        ("n", (i + 1).to_string()),
                        ("question", d.question.clone()),
                        ("choice", d.choice.clone()),
                    ])
                })
                .collect(),
        )
        .rows(
            "slices",
            dag.tickets
                .iter()
                .map(|t| {
                    crate::prompts::row([
                        ("id", t.id.clone()),
                        ("kind", t.kind.as_str().to_string()),
                        ("title", t.title.clone()),
                        (
                            "criteria",
                            if t.acceptance_criteria.is_empty() {
                                "(none)".to_string()
                            } else {
                                t.acceptance_criteria.join(" | ")
                            },
                        ),
                    ])
                })
                .collect(),
        )
        .set("max_criteria", MAX_ACCEPTANCE_CRITERIA.to_string());
    crate::prompts::render(&source.root, "plan/decisions", &data)
}

/// Run `f` with a planner caller set up like plan generation's (role `planner`, the plan's
/// model, usage waits and fallbacks); returns its result and the calls it made.
fn with_planner_caller<A, T>(
    config: &PrismConfig,
    adapter: &A,
    model: &str,
    working_dir: &Path,
    progress: &(dyn Fn(PlanProgress) + Sync),
    options: &PlanOptions<'_>,
    f: impl FnOnce(&Caller<'_>) -> T,
) -> (T, Vec<PlanningCall>)
where
    A: HarnessAdapter + Sync,
{
    let single = SingleAdapterRegistry(adapter);
    let registry: &dyn HarnessRegistry = options.registry.unwrap_or(&single);
    let mut agent = crate::runner::planner_agent(config);
    if !model.trim().is_empty() {
        agent.pair.model = model.trim().to_string();
    }
    let caller = Caller {
        config,
        registry,
        agent,
        prompt_root: options.prompt_root,
        working_dir,
        calls: Mutex::new(Vec::new()),
        exhausted: Mutex::new(Vec::new()),
        progress,
        cancel: options.cancel,
    };
    let out = crate::prompts::with_root(options.prompt_root, || f(&caller));
    let calls = caller.calls.into_inner().unwrap_or_else(|e| e.into_inner());
    (out, calls)
}

/// Apply what the person confirmed to a generated plan: the checks and decisions go into the
/// specification (sections "How we'll know it works" and "Decisions and edge cases") and the
/// plan's spec record, and one planner call carries them into the slices' acceptance criteria
/// (at most [`MAX_ACCEPTANCE_CRITERIA`] each). When that call fails the plan is kept as it was and
/// a `decisions_not_sliced` warning says so: the checks are still listed for the release
/// walkthrough. With nothing confirmed no call is made.
pub fn apply_plan_decisions_with<A>(
    config: &PrismConfig,
    adapter: &A,
    mut plan: GeneratedPlan,
    decisions: &crate::decisions::PlanDecisions,
    working_dir: &Path,
    progress: &(dyn Fn(PlanProgress) + Sync),
    options: &PlanOptions<'_>,
) -> GeneratedPlan
where
    A: HarnessAdapter + Sync,
{
    let decisions = decisions.normalized();
    plan.warnings.retain(|w| w.code != "decisions_not_sliced");
    plan.spec_record.checks = decisions.checks.clone();
    plan.spec_record.decisions = decisions.decisions.clone();
    plan.prd_markdown =
        spec_with_decisions(options.prompt_root, &plan.prd_markdown, &plan.spec_record);
    if decisions.is_empty() {
        return plan;
    }
    let source = PromptSource::load(options.prompt_root, config);
    let prompt = render_decisions_prompt(&source, &plan.dag, &decisions);
    let (patch, calls) = with_planner_caller(
        config,
        adapter,
        &plan.model.clone(),
        working_dir,
        progress,
        options,
        |caller| {
            caller.call_parsed("decisions", &prompt, |text| {
                let value = extract_json_with_key(text, "ticket_criteria").ok_or_else(|| {
                    "the reply holds no JSON object with `ticket_criteria`".to_string()
                })?;
                serde_json::from_value::<CriteriaPatch>(value).map_err(|e| e.to_string())
            })
        },
    );
    plan.planning_calls.extend(calls);
    let mut changed = 0;
    match patch {
        Ok(patch) => {
            for item in patch.ticket_criteria {
                let Some(ticket) = plan.dag.tickets.iter_mut().find(|t| t.id == item.ticket) else {
                    continue;
                };
                let criteria: Vec<String> = clean(&item.criteria)
                    .into_iter()
                    .take(MAX_ACCEPTANCE_CRITERIA)
                    .collect();
                if !criteria.is_empty() && criteria != ticket.acceptance_criteria {
                    ticket.acceptance_criteria = criteria;
                    changed += 1;
                }
            }
            if changed == 0 {
                plan.warnings.push(LintFinding::new(
                    "decisions_not_sliced",
                    "plan",
                    lint_text(
                        "decisions_not_sliced",
                        &[("err", "the reply changed no slice".to_string())],
                    ),
                ));
            }
        }
        Err(err) => plan.warnings.push(LintFinding::new(
            "decisions_not_sliced",
            "plan",
            lint_text("decisions_not_sliced", &[("err", err)]),
        )),
    }
    plan
}

/// Up to [`crate::decisions::MAX_REWRITES_PER_SESSION`] (minus `already_used`) concrete rewrites
/// of vague discovery answers: Rust finds the vague ones with the editable word list, the
/// planner writes two sharper versions each. Nothing vague, or a planner that gives nothing
/// usable, is an empty list.
pub fn suggest_rewrites_with<A>(
    config: &PrismConfig,
    adapter: &A,
    project_name: &str,
    answers: &[crate::decisions::VagueAnswer],
    already_used: usize,
    working_dir: &Path,
    options: &PlanOptions<'_>,
) -> Result<Vec<crate::decisions::RewriteSuggestion>, PlanGenError>
where
    A: HarnessAdapter + Sync,
{
    suggest_rewrites_on(
        config,
        adapter,
        project_name,
        answers,
        already_used,
        "",
        working_dir,
        options,
    )
}

/// [`suggest_rewrites_with`] on the named planning model (empty: the planner role's own).
#[allow(clippy::too_many_arguments)]
pub fn suggest_rewrites_on<A>(
    config: &PrismConfig,
    adapter: &A,
    project_name: &str,
    answers: &[crate::decisions::VagueAnswer],
    already_used: usize,
    planning_model: &str,
    working_dir: &Path,
    options: &PlanOptions<'_>,
) -> Result<Vec<crate::decisions::RewriteSuggestion>, PlanGenError>
where
    A: HarnessAdapter + Sync,
{
    let room = crate::decisions::MAX_REWRITES_PER_SESSION.saturating_sub(already_used);
    let words = crate::decisions::VagueWords::load(options.prompt_root);
    let asked = words.vague_answers(answers, room);
    if asked.is_empty() {
        return Ok(Vec::new());
    }
    let label = |field: &str| match field {
        "target_user" => "who it is for",
        "core_workflows" => "what it must do",
        "constraints" => "limits and what it must not do",
        _ => "an answer",
    };
    let data = PromptData::new()
        .set("project_name", project_name.trim())
        .rows(
            "answers",
            asked
                .iter()
                .map(|(a, terms)| {
                    crate::prompts::row([
                        ("field", a.field.clone()),
                        ("label", label(&a.field).to_string()),
                        ("text", a.text.trim().to_string()),
                        ("terms", terms.join(", ")),
                    ])
                })
                .collect(),
        );
    let prompt = crate::prompts::render(options.prompt_root, "plan/rewrite", &data);
    let (model, _) = resolve_plan_models(
        config,
        &PlanRequest {
            planning_model: planning_model.to_string(),
            ..PlanRequest::default()
        },
    );
    let (reply, _calls) = with_planner_caller(
        config,
        adapter,
        &model,
        working_dir,
        &|_| {},
        options,
        |caller| caller.call("rewrite", prompt.clone()),
    );
    let text = reply.map_err(PlanGenError::Other)?;
    let value = extract_json_with_key(&text, "rewrites")
        .and_then(|v| v.get("rewrites").cloned())
        .unwrap_or(serde_json::Value::Null);
    Ok(crate::decisions::parse_rewrites(&value, &asked))
}

/// A fresh, empty directory for planner calls (removed by [`ScratchDir`]'s drop).
pub struct ScratchDir(PathBuf);

impl ScratchDir {
    pub fn create() -> std::io::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("prism-plan-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------------------------------------
// Writing an unattended-ready workspace
// ---------------------------------------------------------------------------------------------

/// The choices a new project is created with (the wizard's answers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSetup {
    pub harness: String,
    /// The stronger model: plans, reviews (QA) and resolves problems.
    pub planning_model: String,
    /// The faster model: builds the slices.
    pub execution_model: String,
    /// Model for the milestone end-to-end check. `None` uses the planning model.
    #[serde(default)]
    pub e2e_vision_model: Option<String>,
    /// Optional advisor model (`[models.aliases].advisor`).
    #[serde(default)]
    pub advisor_model: Option<String>,
    #[serde(default)]
    pub test_strategy: TestStrategy,
    /// True: `[permissions] mode = "allow_everything"` (agents run any command without asking).
    /// False: `project_commands` (agents run the project's own commands and nothing else).
    #[serde(default)]
    pub run_without_asking: bool,
}

/// Agent specifications every new workspace gets (the ones the default machines reference).
const BUILTIN_AGENT_SPECS: &[(&str, &str)] = &[
    (
        "discovery-grill-me.md",
        include_str!("../.prism/agents/discovery-grill-me.md"),
    ),
    (
        "spec-architect.md",
        include_str!("../.prism/agents/spec-architect.md"),
    ),
    (
        "slice-planner.md",
        include_str!("../.prism/agents/slice-planner.md"),
    ),
    (
        "e2e-implementer.md",
        include_str!("../.prism/agents/e2e-implementer.md"),
    ),
    (
        "e2e-qa-reviewer.md",
        include_str!("../.prism/agents/e2e-qa-reviewer.md"),
    ),
    (
        "vision-e2e.md",
        include_str!("../.prism/agents/vision-e2e.md"),
    ),
    (
        "tdd-author.md",
        include_str!("../.prism/agents/tdd-author.md"),
    ),
    (
        "implementer.md",
        include_str!("../.prism/agents/implementer.md"),
    ),
    (
        "qa-style-reviewer.md",
        include_str!("../.prism/agents/qa-style-reviewer.md"),
    ),
];

/// Built-in specifications a template workspace never overrides in a new project.
const CORE_AGENT_SPECS: &[&str] = &["e2e-implementer.md", "e2e-qa-reviewer.md", "vision-e2e.md"];

/// PRISM's own runtime entries; always written.
const PRISM_GITIGNORE: &str = "\
# PRISM runtime & worktree isolation
.prism/worktrees/
.prism/state/
.prism/cache/
.prism/skills/
";

/// Used when the planner names no patterns for its stack.
const FALLBACK_STACK_IGNORES: &[&str] = &[
    "node_modules/",
    "dist/",
    "target/",
    "__pycache__/",
    "*.pyc",
    ".venv/",
    "*.tsbuildinfo",
];

const MEDIA_GITIGNORE: &str = "# Generated test & media artifacts
playwright-output/
playwright-report/
test-results/
*.webm
*.wav
";

fn clean_ignore_patterns(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in raw {
        let p = p.trim();
        if p.is_empty() || p.starts_with('#') || p.contains('\n') || p.starts_with('!') {
            continue;
        }
        if !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
    out
}

/// PRISM's runtime entries, the stack's patterns (the planner's, else a generic fallback) and
/// the generated test and media artifacts.
fn render_gitignore(patterns: &[String]) -> String {
    let stack: Vec<String> = if patterns.is_empty() {
        FALLBACK_STACK_IGNORES
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        patterns.to_vec()
    };
    format!(
        "{PRISM_GITIGNORE}\n# Build output, caches and dependencies of the stack\n{}\n\n{MEDIA_GITIGNORE}",
        stack.join("\n")
    )
}

/// Turn `config` into the configuration of a new unattended-ready project: the implementation
/// machine of the chosen test strategy, QA pinned to the planning model with the planner's gate
/// commands, the model aliases, `[runner]` defaults and the explicit permission choice.
pub fn apply_project_setup(
    config: &mut PrismConfig,
    setup: &ProjectSetup,
    gate_commands: &[String],
) {
    config.harness.active = setup.harness.trim().to_string();
    // The explicit permission choice lives in `[permissions]`; the legacy Claude-only key is
    // dropped so the two cannot disagree.
    config.harness.claude_permission_mode = None;
    config.permissions = Some(crate::permissions::PermissionsConfig {
        mode: if setup.run_without_asking {
            crate::permissions::PermissionMode::AllowEverything
        } else {
            crate::permissions::PermissionMode::ProjectCommands
        },
        reviewers: config
            .permissions
            .as_ref()
            .map(|p| p.reviewers)
            .unwrap_or_default(),
        allowed_commands: config
            .permissions
            .as_ref()
            .map(|p| p.allowed_commands.clone())
            .unwrap_or_default(),
    });

    let mut models = config.models_config();
    // Resolve through the template's aliases first so an alias never points at itself.
    let planning = models.resolve_alias(setup.planning_model.trim());
    let execution = models.resolve_alias(setup.execution_model.trim());
    let mut set_alias = |alias: &str, target: &str| {
        if !target.is_empty() && target != alias {
            models.aliases.insert(alias.to_string(), target.to_string());
        }
    };
    set_alias("planning", &planning);
    set_alias("fast", &execution);
    let vision = setup
        .e2e_vision_model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| config.resolve_model_alias(m))
        .unwrap_or_else(|| planning.clone());
    set_alias("e2e_vision", &vision);
    match setup
        .advisor_model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        Some(advisor) => {
            let advisor = config.resolve_model_alias(advisor);
            set_alias("advisor", &advisor);
        }
        None => {
            models.aliases.remove("advisor");
        }
    }
    config.models = Some(models);
    if !planning.is_empty() {
        config.planning.default_model = planning;
    }
    if !execution.is_empty() {
        config.planning.default_execution_model = execution;
    }

    config.planning.test_strategy = setup.test_strategy;
    let machine = StateMachine::default_implementation_for(setup.test_strategy);
    let mut states = machine.states;
    for state in &mut states {
        if state.has_role(StateRole::Qa) {
            state.model = Some("planning".to_string());
            state.required_commands = clean(gate_commands);
        }
    }
    config.state_machines.implementation = SingleStateMachineConfig {
        policy: machine.policy,
        states,
        ..Default::default()
    };
    // Roles name a harness plus a model: the planner, QA and the milestone check run on the
    // planning model, the implementer (and the test author) on the execution model. A fallback a
    // template already configured for a role is kept.
    let harness = config.harness.active.clone();
    let execution = config.planning.default_execution_model.clone();
    let planning = config.planning.default_model.clone();
    let mut set_role = |role: &str, model: &str| {
        if model.trim().is_empty() {
            return;
        }
        let entry = config.roles.entry(role.to_string()).or_default();
        entry.harness = Some(harness.clone());
        entry.model = Some(model.to_string());
    };
    set_role(crate::runner::PLANNER_ROLE, &planning);
    set_role(StateRole::Implement.as_str(), &execution);
    if setup.test_strategy == TestStrategy::Tdd {
        set_role(StateRole::TestAuthor.as_str(), &execution);
    }
    set_role(StateRole::Qa.as_str(), &planning);
    set_role(StateRole::MilestoneE2e.as_str(), &vision);
    if setup.test_strategy != TestStrategy::Tdd {
        config.roles.remove(StateRole::TestAuthor.as_str());
    }
    if config.runner.is_none() {
        config.runner = Some(RunnerConfig::default());
    }
}

/// Everything [`write_project_workspace`] puts on disk.
pub struct ProjectFiles<'a> {
    pub spec_markdown: &'a str,
    pub dag: &'a TicketDag,
    pub launch_config: Option<&'a LaunchConfig>,
    /// Planner calls whose usage is recorded into the workspace (role `planner`).
    pub planning_calls: &'a [PlanningCall],
    /// A workspace whose `.prism/agents/*.md` are copied first (the built-in ones fill the gaps).
    pub agent_template_root: Option<&'a Path>,
    /// The checks, decisions and clarifications kept next to the plan.
    pub spec_record: Option<&'a crate::decisions::SpecRecord>,
    /// Who approved the plan (`wizard`, `cli`): a logged approval event with the time. `None`
    /// logs nothing.
    pub approved_by: Option<&'a str>,
    /// For a folder that is not a repository yet: `git init` (and the identity) but no first
    /// commit. The caller still has files to write and then makes the one commit with
    /// [`commit_initial_workspace`], so a new project has one commit, not two.
    pub defer_initial_commit: bool,
}

/// The first commit of a new repository: everything in the folder that `.gitignore` leaves in.
/// In-process (libgit2) unless the repository has commit hooks (an `init.templateDir` or
/// `core.hooksPath` that supplies them): libgit2 runs none, so then the `git` command line makes
/// the commit and the hooks run as the user set them up.
pub fn commit_initial_workspace(root: &Path, message: &str) -> Result<(), PlanGenError> {
    if !crate::gitread::has_commit_hooks(root) {
        return crate::gitread::commit_all(root, message)
            .map(|_| ())
            .map_err(PlanGenError::Other);
    }
    for args in [vec!["add", "-A"], vec!["commit", "-m", message]] {
        let out = crate::process_util::command("git")
            .arg("--no-optional-locks")
            .args(&args)
            .current_dir(root)
            .output()
            .map_err(io_err(format!("failed to run git {args:?}")))?;
        if !out.status.success() {
            return Err(PlanGenError::Other(format!(
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
    }
    Ok(())
}

/// Write a project workspace: configuration, specification, ticket DAG (every ticket queued in
/// the machine's first state), launch config, agent specifications, `.gitignore`, the planner's
/// token usage and, for a new directory, a git repository with an initial commit.
///
/// Returns the DAG as written.
pub fn write_project_workspace(
    workspace_root: &Path,
    config: &PrismConfig,
    files: &ProjectFiles<'_>,
) -> Result<TicketDag, PlanGenError> {
    if let Some(pid) = active_run_pid(workspace_root) {
        return Err(PlanGenError::RunActive(pid));
    }
    if config.state_machines.implementation.states.is_empty() {
        return Err(PlanGenError::Other(
            "the implementation state machine has no states".into(),
        ));
    }
    let mut dag = files.dag.clone();
    let flow_problems = config.state_machines.unknown_flow_problems(
        dag.tickets
            .iter()
            .map(|t| (t.id.as_str(), t.flow.as_deref())),
    );
    if !flow_problems.is_empty() {
        return Err(PlanGenError::Other(flow_problems.join("; ")));
    }
    for ticket in &mut dag.tickets {
        ticket.status = TicketStatus::Queued;
        // A ticket starts at the first state of its own flow.
        ticket.implementation_state = config
            .state_machines
            .flow(ticket.flow.as_deref())
            .states
            .first()
            .map(|s| s.id.clone())
            .ok_or_else(|| {
                PlanGenError::Other(format!("the flow of ticket {} has no states", ticket.id))
            })?;
        if ticket.model_assignment.model.trim().is_empty() {
            ticket.model_assignment.model = config.planning.default_execution_model.clone();
        }
        if ticket.worktree_branch.is_none() {
            ticket.worktree_branch = Some(TicketDag::worktree_branch_for(&ticket.id));
        }
    }
    dag.validate()?;

    let prism_dir = workspace_root.join(".prism");
    let agents_dir = prism_dir.join("agents");
    std::fs::create_dir_all(&agents_dir).map_err(io_err("failed to create .prism/agents"))?;

    let config_path = workspace_root.join("prism.config.toml");
    config
        .save_to_file(&config_path)
        .map_err(|e| PlanGenError::Other(format!("failed to write prism.config.toml: {e}")))?;

    let dag_path = prism_dir.join("tickets-dag.json");
    dag.save_to_file(&dag_path)
        .map_err(|e| PlanGenError::Other(e.to_string()))?;

    let spec_rel = crate::fs_util::safe_relative_path(&config.planning.spec_path)
        .unwrap_or_else(|| PathBuf::from(crate::config::DEFAULT_SPEC_PATH));
    let spec_path = workspace_root.join(spec_rel);
    if let Some(parent) = spec_path.parent() {
        std::fs::create_dir_all(parent).map_err(io_err("failed to create the spec directory"))?;
    }
    std::fs::write(&spec_path, files.spec_markdown)
        .map_err(io_err("failed to write the specification"))?;

    if let Some(launch) = files.launch_config {
        let json =
            serde_json::to_string_pretty(launch).map_err(|e| PlanGenError::Other(e.to_string()))?;
        std::fs::write(
            workspace_root.join(LAUNCH_CONFIG_REL_PATH),
            format!("{json}\n"),
        )
        .map_err(io_err("failed to write .prism/launch.json"))?;
    }

    // Prompt templates: the template workspace's own (edited) files first, then the factory
    // default for every file that is still missing. Creating a workspace is one of the moments
    // defaults are written; nothing that exists is replaced.
    if let Some(template) = files.agent_template_root {
        let mut stack = vec![template.join(crate::prompts::PROMPTS_REL_DIR)];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
                    if let Ok(rel) = path.strip_prefix(template) {
                        let dest = workspace_root.join(rel);
                        if !dest.exists() {
                            if let Some(parent) = dest.parent() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            let _ = std::fs::copy(&path, &dest);
                        }
                    }
                }
            }
        }
    }

    // The end-to-end flow's own specifications always come from PRISM: a template workspace may
    // hold older, project-specific versions of them.
    for (name, content) in BUILTIN_AGENT_SPECS {
        // ...but a file that already exists in this workspace is the user's and is kept.
        if CORE_AGENT_SPECS.contains(name) && !agents_dir.join(name).exists() {
            std::fs::write(agents_dir.join(name), content)
                .map_err(io_err(format!("failed to write {name}")))?;
        }
    }
    if let Some(template) = files.agent_template_root {
        if let Ok(entries) = std::fs::read_dir(template.join(".prism").join("agents")) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("md") {
                    continue;
                }
                if let Some(name) = path.file_name() {
                    let dest = agents_dir.join(name);
                    if !dest.exists() {
                        let _ = std::fs::copy(&path, &dest);
                    }
                }
            }
        }
    }
    for (name, content) in BUILTIN_AGENT_SPECS {
        let dest = agents_dir.join(name);
        if !dest.exists() {
            std::fs::write(&dest, content).map_err(io_err(format!("failed to write {name}")))?;
        }
    }
    crate::prompts::ensure_files(workspace_root);
    crate::scaffold::ensure_files(workspace_root);
    crate::design::ensure_files(workspace_root);
    crate::decisions::ensure_vague_words_file(workspace_root);
    if let Some(record) = files.spec_record.filter(|r| !r.is_empty()) {
        record
            .save(workspace_root)
            .map_err(io_err("failed to write .prism/spec-record.json"))?;
    }

    let gitignore = workspace_root.join(".gitignore");
    if !gitignore.exists() {
        std::fs::write(&gitignore, render_gitignore(&files.dag.ignore_patterns))
            .map_err(io_err("failed to write .gitignore"))?;
    }

    if !workspace_root.join(".git").exists() {
        crate::gitread::init_repo(workspace_root).map_err(PlanGenError::Other)?;
        crate::gitread::ensure_identity(workspace_root).map_err(PlanGenError::Other)?;
        if !files.defer_initial_commit {
            commit_initial_workspace(workspace_root, "chore(prism): initialize project workspace")?;
        }
    }

    // A new plan starts a new run: stale run state of an earlier plan would not match the DAG.
    let stale = load_run_state(workspace_root)
        .ok()
        .flatten()
        .is_some_and(|rs| {
            rs.tickets.len() != dag.tickets.len()
                || dag.tickets.iter().any(|t| !rs.tickets.contains_key(&t.id))
        });
    if stale {
        let _ = std::fs::remove_file(crate::runner::run_state_path(workspace_root));
    }
    if !files.planning_calls.is_empty() {
        let mut state = match load_run_state(workspace_root).ok().flatten() {
            Some(existing) => existing,
            None => init_run_state_from_workspace(workspace_root, &dag, &dag_path, config, 2)
                .map_err(|e| PlanGenError::Other(e.to_string()))?,
        };
        // Plan generation ran as role `planner`, on that role's harness.
        let planner_harness = planner_agent(config).pair.harness;
        for call in files.planning_calls {
            record_planner_usage_on(
                workspace_root,
                &mut state,
                Some(&planner_harness),
                &call.model,
                &format!("plan {}", call.label),
                &call.usage,
            )
            .map_err(|e| PlanGenError::Other(e.to_string()))?;
        }
        save_run_state(workspace_root, &state).map_err(|e| PlanGenError::Other(e.to_string()))?;
    }
    if let Some(who) = files.approved_by {
        log_plan_approval(workspace_root, who, &dag, files.spec_record);
    }
    Ok(dag)
}

/// The explicit approval event: a person approved this plan, and when. Written to the ticket
/// board (author `human`, `metadata.outcome = plan_approved`, `approved_at`); a failed write never
/// stops project creation.
fn log_plan_approval(
    workspace_root: &Path,
    who: &str,
    dag: &TicketDag,
    record: Option<&crate::decisions::SpecRecord>,
) {
    let now = epoch_now();
    let default = crate::decisions::SpecRecord::default();
    let record = record.unwrap_or(&default);
    let by_person = record
        .checks
        .iter()
        .filter(|c| c.source == crate::decisions::CheckSource::UserConfirmed)
        .count()
        + record.decisions.iter().filter(|d| d.user_decided).count();
    let body = crate::prompts::phrase(
        workspace_root,
        "board/records",
        "plan_approved",
        &[
            ("who", who.to_string()),
            ("time", crate::runner::format_epoch_utc(now)),
            ("slices", dag.tickets.len().to_string()),
            ("checks", record.checks.len().to_string()),
            ("decisions", record.decisions.len().to_string()),
            ("by_person", by_person.to_string()),
        ],
    );
    let entry = crate::board::BoardEntry::new(
        crate::board::GENERAL_SUBJECT,
        crate::board::BoardKind::Decision,
        "human",
        body,
    )
    .meta("outcome", "plan_approved")
    .meta("approved_by", who)
    .meta("approved_at", crate::runner::format_epoch_utc(now))
    .meta("approved_at_epoch_secs", now);
    if let Err(err) = crate::board::append_board_entry(workspace_root, entry) {
        eprintln!("prism: could not log the plan approval: {err}");
    }
}

/// Planner token usage per model, summed over `calls`.
pub fn planning_usage_by_model(calls: &[PlanningCall]) -> BTreeMap<String, TokenUsage> {
    let mut out: BTreeMap<String, TokenUsage> = BTreeMap::new();
    for call in calls {
        out.entry(call.model.clone())
            .or_default()
            .accumulate(&call.usage);
    }
    out
}

/// The harness a fresh project starts with.
pub const STARTER_HARNESS: &str = "claude";
/// The stronger (planning) model a fresh project starts with.
pub const STARTER_PLANNING_MODEL: &str = "claude-sonnet-5-5";
/// The faster (execution) model a fresh project starts with.
pub const STARTER_EXECUTION_MODEL: &str = "claude-haiku-5-5";

/// The configuration a fresh project starts with: Claude Code, the stronger model for planning and
/// the faster one for execution. The desktop app and the CLI both start from this.
pub fn default_starter_config() -> PrismConfig {
    starter_config(
        STARTER_HARNESS,
        STARTER_PLANNING_MODEL,
        STARTER_EXECUTION_MODEL,
    )
}

/// A neutral configuration for a project that has no template to start from: the default planning
/// machine, the implementation machine of the default test strategy, no endpoints.
pub fn starter_config(harness: &str, planning_model: &str, execution_model: &str) -> PrismConfig {
    let planning_sm = StateMachine::default_planning();
    let strategy = TestStrategy::default();
    let impl_sm = StateMachine::default_implementation_for(strategy);
    let mut context_limits = HashMap::new();
    context_limits.insert("default".to_string(), 100_000);
    PrismConfig {
        harness: crate::config::HarnessConfig::for_harness(harness),
        planning: crate::config::PlanningConfig {
            default_model: planning_model.to_string(),
            default_execution_model: execution_model.to_string(),
            generic_prompt_due_diligence: true,
            ui_default_profile: String::new(),
            test_strategy: strategy,
            spec_path: crate::config::DEFAULT_SPEC_PATH.into(),
            max_critical_path_ratio: crate::config::DEFAULT_MAX_CRITICAL_PATH_RATIO,
        },
        context_limits,
        git: crate::config::GitConfig {
            use_worktrees: true,
            worktree_root: ".prism/worktrees".into(),
            stable_tag_prefix: "prism-stable-".into(),
            merge_gate_commands: Vec::new(),
        },
        ui: crate::config::UiConfig {
            theme: "dark+".into(),
            chrome_budget_px: 122,
            command_palette_shortcuts: vec!["Ctrl+P".into(), "Ctrl+K".into()],
            orthogonal_gantt_connectors: true,
        },
        models: Some(crate::config::ModelsConfig::default()),
        standup_review: None,
        runner: Some(RunnerConfig::default()),
        acceptance: None,
        design: None,
        budget: None,
        pricing: None,
        roles: HashMap::new(),
        ladders: HashMap::new(),
        escalation: None,
        fallbacks: Vec::new(),
        harnesses: HashMap::new(),
        permissions: None,
        preflight: None,
        nav: None,
        scopes: None,
        packs: None,
        domains: Default::default(),
        state_machines: crate::config::DualStateMachineConfig {
            planning: SingleStateMachineConfig {
                policy: planning_sm.policy,
                states: planning_sm.states,
                ..Default::default()
            },
            implementation: SingleStateMachineConfig {
                policy: impl_sm.policy,
                states: impl_sm.states,
                ..Default::default()
            },
            flows: Default::default(),
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_slice_that_changes_scaffold_tested_error_behaviour_must_own_that_test_file() {
        let root = crate::test_tmp::registered("prism-lint-scaffold-tests");
        let outline = Outline {
            scaffold_choice: Some(ScaffoldChoice {
                id: "rust-cli".into(),
                parameters: [(
                    "project_name".to_string(),
                    serde_json::json!("Line Counter"),
                )]
                .into_iter()
                .collect(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let epic = OutlineEpic {
            id: "e1".into(),
            title: "E".into(),
            scope: String::new(),
            milestone_id: "m1".into(),
            depends_on: vec![],
        };
        let slice = |key: &str, owned: &str| SliceSpec {
            key: key.into(),
            title: "Count lines".into(),
            description: "An unknown first argument routes to count".into(),
            acceptance_criteria: vec!["an unknown first argument counts lines".into()],
            owned_paths: vec![owned.into()],
            ..Default::default()
        };
        let slices = vec![
            slice("bad", "src/commands/count.rs"),
            slice("ok", "tests/cli.rs"),
        ];
        let findings = lint_scaffold_tests(&root, &outline, &epic, &slices);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].code, "scaffold_test_conflict");
        assert_eq!(findings[0].subject, "e1/bad");
        assert!(findings[0].message.contains("tests/cli.rs"), "{findings:?}");
        let scaffold = crate::scaffold::load(&root, "rust-cli").unwrap();
        let listing = rendered_tests(&outline, &scaffold);
        assert!(
            listing.contains("unknown_command_exits_with_usage_error"),
            "{listing}"
        );
    }

    #[test]
    fn output_layer_near_misses_resolve_and_unknown_ones_are_repairable_not_fatal() {
        let layers: Vec<String> = vec![
            "bundled PDFium rendering library".into(),
            "Vite + TypeScript UI (feature folders)".into(),
            "Tauri shell".into(),
        ];
        assert_eq!(
            matching_layer("vite + typescript ui", &layers).as_deref(),
            Some("Vite + TypeScript UI (feature folders)")
        );
        assert_eq!(
            matching_layer("Tauri shell", &layers).as_deref(),
            Some("Tauri shell")
        );
        assert_eq!(matching_layer("ui", &layers), None);

        // The reply Inkling 2 Mini gave twice in local run E: parsed, near-miss resolved.
        let reply = r#"{"spec_markdown":"Spec","epics":[{"id":"E1","title":"Open"}],
            "architectural_layers":["bundled PDFium rendering library","Vite + TypeScript UI (feature folders)","Tauri shell"],
            "output_layers":["Tauri shell","Vite + TypeScript UI"]}"#;
        let outline = parse_outline(reply).expect("a layer near-miss must not reject the outline");
        assert_eq!(
            outline.output_layers,
            vec!["Tauri shell", "Vite + TypeScript UI (feature folders)"]
        );
        assert!(unknown_output_layers(&outline).is_empty());

        // A name that matches nothing survives parsing for the repair round, then normalising
        // falls back to the user-facing (last) layer with a warning.
        let reply = r#"{"spec_markdown":"Spec","epics":[{"id":"E1","title":"Open"}],
            "architectural_layers":["core","app shell"],"output_layers":["ui"]}"#;
        let mut outline = parse_outline(reply).expect("an unknown output layer is a lint finding");
        assert_eq!(unknown_output_layers(&outline), vec!["ui"]);
        let mut warnings = Vec::new();
        normalize_outline(&mut outline, &mut warnings);
        assert_eq!(outline.output_layers, vec!["app shell"]);
        assert!(warnings.iter().any(|w| w.code == "unknown_output_layer"));
    }

    #[test]
    fn single_layer_slices_are_errors_and_missing_output_layers_are_only_a_preference() {
        let outline = Outline {
            architectural_layers: vec!["Data".into(), "Core".into(), "UI".into()],
            output_layers: vec!["UI".into()],
            ..Default::default()
        };
        let epic = OutlineEpic {
            id: "e1".into(),
            title: "E".into(),
            scope: String::new(),
            milestone_id: "m1".into(),
            depends_on: vec![],
        };
        let slice = |key: &str, kind: &str, layers: &[&str]| SliceSpec {
            key: key.into(),
            title: key.into(),
            description: "d".into(),
            acceptance_criteria: vec!["works".into()],
            owned_paths: vec![format!("src/{key}.rs")],
            layers_impacted: layers.iter().map(|l| l.to_string()).collect(),
            kind: kind.into(),
            ..Default::default()
        };
        let slices = vec![
            slice("one", "component", &["Core"]),
            slice("two", "component", &["Core", "Data"]),
            slice("full", "vertical", &["Core", "UI"]),
            slice("skel", "skeleton", &["Core"]),
        ];
        let findings = lint_epic(
            Path::new("/nonexistent"),
            &outline,
            &epic,
            &slices,
            &crate::domains::DomainMap::default(),
        );
        let codes = |code: &str| -> Vec<&str> {
            findings
                .iter()
                .filter(|f| f.code == code)
                .map(|f| f.subject.as_str())
                .collect()
        };
        assert_eq!(codes("single_layer"), vec!["e1/one"], "{findings:?}");
        // Preference only, worded as one: the two-layer component and the one-layer one reach no
        // user-facing layer; the vertical slice and the skeleton do not warn.
        assert_eq!(
            codes("not_vertical"),
            vec!["e1/one", "e1/two"],
            "{findings:?}"
        );
        let warning = findings.iter().find(|f| f.code == "not_vertical").unwrap();
        assert!(warning.message.contains("prefer"), "{}", warning.message);

        // The deterministic fix gives every non-skeleton slice a second layer.
        let mut fixed = slices.clone();
        normalize_slices(&outline, &epic, &mut fixed);
        assert_eq!(
            fixed[0].layers_impacted,
            vec!["Core".to_string(), "UI".to_string()]
        );
        assert_eq!(
            fixed[1].layers_impacted,
            vec!["Core".to_string(), "Data".to_string()]
        );
        assert_eq!(fixed[3].layers_impacted, vec!["Core".to_string()]);
    }

    use super::*;

    #[test]
    fn shared_files_must_be_owned_by_the_slices_that_touch_them_and_ordered() {
        use crate::dag::{Assignee, ModelAssignment, Ticket, TicketStatus};
        let ticket = |id: &str, deps: &[&str], desc: &str, owned: &[&str]| Ticket {
            scope: None,
            flow: None,
            domain: None,
            prompt_flags: Vec::new(),
            id: id.into(),
            title: format!("Ticket {id}"),
            description: desc.into(),
            status: TicketStatus::Queued,
            depends_on: deps.iter().map(|d| d.to_string()).collect(),
            layers_impacted: vec![],
            implementation_state: "implement".into(),
            model_assignment: ModelAssignment {
                model: "m".into(),
                rationale: String::new(),
                user_override: false,
                context_tokens: 1000,
            },
            worktree_branch: None,
            milestone_id: None,
            assignee: Assignee::Model,
            acceptance_criteria: vec!["works".into()],
            owned_paths: owned.iter().map(|o| o.to_string()).collect(),
            gate_commands: vec!["gate".into()],
            requires: vec![],
            kind: Default::default(),
            integrates: vec![],
        };
        let mut dag = TicketDag {
            project_id: "p".into(),
            project_name: "p".into(),
            project_summary: String::new(),
            domain_profile: None,
            architectural_layers: vec![],
            output_layers: vec![],
            tickets: vec![
                ticket("A", &[], "wires app/main.x", &["app/main.x"]),
                ticket("B", &[], "edits app/main.x too", &["app/main.x"]),
                ticket("C", &["A"], "also edits app/main.x", &["app/main.x"]),
                ticket("D", &[], "extends app/main.x", &["app/other.x"]),
            ],
            milestones: vec![],
            conventions: Conventions {
                shared_files: vec!["app/main.x".into()],
                ..Default::default()
            },
            prerequisites: vec![],
            ignore_patterns: vec![],
            setup_commands: vec![],
            scaffold: None,
        };
        let findings = lint_plan(&dag, &["gate".to_string()], &HashSet::new());
        let codes: Vec<(&str, &str)> = findings
            .iter()
            .filter(|f| f.code.starts_with("shared_file"))
            .map(|f| (f.code.as_str(), f.subject.as_str()))
            .collect();
        assert!(
            codes.contains(&("shared_file_unordered", "A+B")),
            "{codes:?}"
        );
        assert!(
            codes.contains(&("shared_file_unordered", "B+C")),
            "{codes:?}"
        );
        assert!(
            !codes.contains(&("shared_file_unordered", "A+C")),
            "A reaches C"
        );
        assert!(codes.contains(&("shared_file_not_owned", "D")), "{codes:?}");
        assert!(findings.iter().any(|f| f.message.contains("app/main.x")));
        // Ordering B after A and C, and owning the file in D, clears every finding.
        dag.tickets[1].depends_on = vec!["C".into()];
        dag.tickets[3].owned_paths.push("app/".into());
        dag.tickets[3].depends_on = vec!["B".into()];
        let after = lint_plan(&dag, &["gate".to_string()], &HashSet::new());
        assert!(
            !after.iter().any(|f| f.code.starts_with("shared_file")),
            "{after:?}"
        );
    }

    #[test]
    fn owned_paths_overlap_when_equal_or_nested() {
        assert!(paths_overlap("src/app.rs", "./src/app.rs"));
        assert!(paths_overlap("src/ui/", "src/ui/button.rs"));
        assert!(paths_overlap("src/ui/**", "src/ui/button.rs"));
        assert!(paths_overlap(".", "anything"));
        assert!(!paths_overlap("src/ui", "src/uix/button.rs"));
        assert!(!paths_overlap("src/a.rs", "src/b.rs"));
    }

    #[test]
    fn extracts_the_last_object_with_the_key_and_ignores_the_signal() {
        let text = "intro {\"x\": 1}\n```json\n{\"slices\": [{\"key\": \"a\", \"title\": \"A {brace}\"}]}\n```\n{\"signal\": \"advance\", \"summary\": \"s\"}";
        let value = extract_json_with_key(text, "slices").unwrap();
        assert_eq!(value["slices"][0]["key"], "a");
        assert!(extract_json_with_key(text, "epics").is_none());
    }

    #[test]
    fn epic_cycles_are_detected() {
        let epic = |id: &str, deps: &[&str]| OutlineEpic {
            id: id.into(),
            depends_on: deps.iter().map(|d| d.to_string()).collect(),
            ..Default::default()
        };
        assert!(epic_cycle(&[epic("A", &[]), epic("B", &["A"])]).is_none());
        assert!(epic_cycle(&[epic("A", &["B"]), epic("B", &["A"])]).is_some());
    }
}
