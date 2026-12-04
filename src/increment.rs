//! "Add to this project": extend a finished or running plan with a new release.
//!
//! An increment is a small plan of its own (a milestone, tickets, a spec addendum and the
//! decisions behind it). [`merge_increment`] folds it into the existing ticket DAG without touching
//! the finished work; [`apply_increment`] writes it, either straight to the workspace (no active
//! run) or through the run's inbox (the runner stays the single writer while it works).
//!
//! This module holds no prompts: planning an increment with a model ([`plan_increment_with`])
//! reads its wording from `.prism/prompts/plan/increment-*.md`.

use crate::config::PrismConfig;
use crate::dag::{DagError, ReleaseMilestone, Ticket, TicketDag, TicketStatus};
use crate::decisions::{PlanDecisions, Proposals, SpecRecord};
use crate::harness::HarnessAdapter;
use crate::plan_gen::{LintFinding, PlanGenError, PlanOptions, PlanProgress, PlanningCall};
use crate::run_control::{active_run_pid, append_inbox_request, ControlRequest};
use crate::runner::{default_dag_path, load_run_state, save_run_state, RunState, RunStatus};
use crate::scope::Scope;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use thiserror::Error;

/// What the person asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncrementRequest {
    pub description: String,
    #[serde(default)]
    pub constraints: String,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub planning_model: Option<String>,
    #[serde(default)]
    pub execution_model: Option<String>,
    /// Plan the work inside this scope (`.prism/scopes/<id>.toml`); none for unscoped work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// A new ticket that must finish before an existing, still queued ticket may start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncrementPrerequisite {
    /// The new ticket, by the id it has in the increment.
    pub new_ticket: String,
    /// The existing ticket that waits for it (must be Queued).
    pub target: String,
}

/// The part of an increment that changes the project (what the runner receives).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncrementPatch {
    /// Label of the new release milestone; its id and version are assigned by the merge.
    pub milestone_label: String,
    /// The scope of the new milestone and its tickets; none for unscoped work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The new tickets under the ids the plan gave them; the merge renumbers them. Their
    /// dependencies may name each other, existing tickets, or (for a superseded one) its
    /// replacement is used.
    pub tickets: Vec<Ticket>,
    #[serde(default)]
    pub prerequisite_for: Vec<IncrementPrerequisite>,
    /// Markdown appended to the specification under a "vX.Y.0: label" heading.
    #[serde(default)]
    pub spec_addendum: String,
    /// Checks and decisions that go into `.prism/spec-record.json` next to the earlier ones.
    #[serde(default)]
    pub decisions: PlanDecisions,
}

/// A planned increment, for review and then `apply_increment`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncrementPlan {
    #[serde(flatten)]
    pub patch: IncrementPatch,
    #[serde(default)]
    pub proposals: Proposals,
    #[serde(default)]
    pub budget_estimate: Option<crate::budget::BaselineEstimate>,
    #[serde(default)]
    pub warnings: Vec<LintFinding>,
    #[serde(default)]
    pub planning_calls: Vec<PlanningCall>,
}

impl IncrementPlan {
    pub fn new(patch: IncrementPatch) -> Self {
        Self {
            patch,
            proposals: Proposals::default(),
            budget_estimate: None,
            warnings: Vec::new(),
            planning_calls: Vec::new(),
        }
    }
}

/// How an applied increment reached the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ApplyMode {
    /// No run was active: files written, state reopened, committed (the short commit id, when the
    /// workspace is a repository with something to commit).
    Written { commit: Option<String> },
    /// A run is active: the request waits in its inbox and the runner applies it at a safe point.
    Queued,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum IncrementError {
    #[error("the increment has no tickets")]
    NoTickets,
    #[error("increment ticket id '{0}' is invalid or used twice")]
    BadTicketId(String),
    #[error("increment ticket '{ticket}' uses unknown architectural layer '{layer}'")]
    UnknownLayer { ticket: String, layer: String },
    #[error("increment ticket '{ticket}' depends on unknown ticket '{dependency}'")]
    UnknownDependency { ticket: String, dependency: String },
    #[error("increment ticket '{ticket}' depends on superseded ticket '{dependency}', which has no replacement")]
    SupersededDependency { ticket: String, dependency: String },
    #[error("increment ticket '{0}' has no acceptance criteria")]
    NoCriteria(String),
    #[error(
        "ticket '{target}' cannot wait for the increment: it is {status}, only queued tickets can"
    )]
    PrerequisiteNotQueued { target: String, status: String },
    #[error("prerequisite link names unknown ticket '{0}'")]
    UnknownPrerequisiteTicket(String),
    #[error("the increment names scope `{0}`, which has no scope file")]
    UnknownScope(String),
    #[error("{0}")]
    Wiring(String),
    #[error("the plan after the merge is invalid: {0}")]
    Invalid(#[from] DagError),
    #[error("the plan after the merge has a problem in the new work: {0}")]
    Lint(String),
}

/// Lint codes that make a merged increment unacceptable (the rest are warnings).
const FATAL_LINT_CODES: &[&str] = &[
    "no_acceptance_criteria",
    "too_many_acceptance_criteria",
    "unknown_dependency",
    "dependency_cycle",
    "unknown_layer",
    "unknown_output_layer",
    "owned_outside_scope",
];

/// `(major, minor, patch)` of `v1.2.3` / `1.2.3` (missing parts are 0).
fn parse_version(version: &str) -> Option<(u64, u64, u64)> {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    let mut parts = trimmed
        .split('.')
        .map(|p| p.split(['-', '+']).next().unwrap_or("").parse::<u64>());
    let major = parts.next()?.ok()?;
    let minor = parts.next().and_then(Result::ok).unwrap_or(0);
    let patch = parts.next().and_then(Result::ok).unwrap_or(0);
    Some((major, minor, patch))
}

/// The version after the highest one in the plan: the next minor release (`v0.1.0` -> `v0.2.0`).
pub(crate) fn next_version(milestones: &[ReleaseMilestone]) -> String {
    let highest = milestones
        .iter()
        .filter_map(|m| parse_version(&m.version))
        .max();
    match highest {
        Some((major, minor, _)) => format!("v{major}.{}.0", minor + 1),
        None => format!("v0.{}.0", milestones.len() + 1),
    }
}

/// A milestone id that continues the numbering of the last one (`M2` -> `M3`) or is `M<n>`.
fn next_milestone_id(milestones: &[ReleaseMilestone]) -> String {
    let taken: HashSet<&str> = milestones.iter().map(|m| m.id.as_str()).collect();
    let split = |id: &str| -> Option<(String, usize)> {
        let digits = id.chars().rev().take_while(char::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let (prefix, number) = id.split_at(id.len() - digits);
        number.parse().ok().map(|n| (prefix.to_string(), n))
    };
    let (prefix, mut n) = milestones
        .last()
        .and_then(|m| split(&m.id))
        .map(|(p, n)| (p, n + 1))
        .unwrap_or_else(|| ("M".to_string(), milestones.len() + 1));
    loop {
        let candidate = format!("{prefix}{n}");
        if !taken.contains(candidate.as_str()) {
            return candidate;
        }
        n += 1;
    }
}

/// The live tickets that replaced a superseded one (split ids are `<original><letter>` or
/// `<original>-<n>`), looking through replacements that were themselves superseded.
fn replacements_of(dag: &TicketDag, original: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut pending = vec![original.to_string()];
    let mut seen: HashSet<String> = HashSet::new();
    while let Some(current) = pending.pop() {
        if !seen.insert(current.clone()) {
            continue;
        }
        for ticket in &dag.tickets {
            let Some(rest) = ticket.id.strip_prefix(&current) else {
                continue;
            };
            let split_suffix = (rest.len() == 1 && rest.chars().all(|c| c.is_ascii_lowercase()))
                || rest
                    .strip_prefix('-')
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            if !split_suffix {
                continue;
            }
            if ticket.status == TicketStatus::Superseded {
                pending.push(ticket.id.clone());
            } else if !found.contains(&ticket.id) {
                found.push(ticket.id.clone());
            }
        }
    }
    found
}

/// Fold `inc` into `dag`: a new release milestone with the next version, new tickets numbered on
/// from the highest existing `T<nn>`, nothing else of the finished plan changed (except that a
/// queued ticket may be told to wait for new work). Pure: `dag` is not modified.
pub fn merge_increment(dag: &TicketDag, inc: &IncrementPatch) -> Result<TicketDag, IncrementError> {
    merge_increment_scoped(dag, inc, &[])
}

/// [`merge_increment`] that also knows the project's scope files: a scoped increment must name a
/// scope in `scopes`, every `owned_paths` entry of its tickets must lie under one of the scope's
/// `change` paths (lint code `owned_outside_scope`), and a ticket with no checks of its own gets
/// the scope's `checks.ticket`. With no scopes given the tag is applied without those checks.
pub fn merge_increment_scoped(
    dag: &TicketDag,
    inc: &IncrementPatch,
    scopes: &[Scope],
) -> Result<TicketDag, IncrementError> {
    if inc.tickets.is_empty() {
        return Err(IncrementError::NoTickets);
    }
    let mut merged = dag.clone();
    let scope_id = inc
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let scope_file = match (&scope_id, scopes.is_empty()) {
        (Some(id), false) => Some(
            scopes
                .iter()
                .find(|s| &s.id == id)
                .ok_or_else(|| IncrementError::UnknownScope(id.clone()))?,
        ),
        _ => None,
    };

    // New ids: continue the existing numbering, in the plan's order.
    let mut reserved: HashSet<String> = HashSet::new();
    let mut id_map: HashMap<String, String> = HashMap::new();
    for ticket in &inc.tickets {
        let old = ticket.id.trim();
        if !crate::planner::valid_ticket_id(old) || id_map.contains_key(old) {
            return Err(IncrementError::BadTicketId(ticket.id.clone()));
        }
        let new_id = crate::planner::generate_added_id(dag, &reserved);
        reserved.insert(new_id.clone());
        id_map.insert(old.to_string(), new_id);
    }

    let milestone_id = next_milestone_id(&dag.milestones);
    let layers: HashSet<&str> = dag
        .architectural_layers
        .iter()
        .map(String::as_str)
        .collect();
    let mut new_ids: Vec<String> = Vec::with_capacity(inc.tickets.len());

    for source in &inc.tickets {
        let id = id_map[source.id.trim()].clone();
        let mut ticket = source.clone();
        ticket.id = id.clone();
        for layer in &ticket.layers_impacted {
            if !layers.contains(layer.as_str()) {
                return Err(IncrementError::UnknownLayer {
                    ticket: id,
                    layer: layer.clone(),
                });
            }
        }
        if ticket
            .acceptance_criteria
            .iter()
            .all(|c| c.trim().is_empty())
        {
            return Err(IncrementError::NoCriteria(id));
        }
        let mut depends_on: Vec<String> = Vec::new();
        for dep in &source.depends_on {
            let dep = dep.trim();
            let resolved: Vec<String> = if let Some(new_id) = id_map.get(dep) {
                vec![new_id.clone()]
            } else {
                match dag.tickets.iter().find(|t| t.id == dep) {
                    None => {
                        return Err(IncrementError::UnknownDependency {
                            ticket: id,
                            dependency: dep.to_string(),
                        })
                    }
                    Some(t) if t.status == TicketStatus::Superseded => {
                        let replacements = replacements_of(dag, dep);
                        if replacements.is_empty() {
                            return Err(IncrementError::SupersededDependency {
                                ticket: id,
                                dependency: dep.to_string(),
                            });
                        }
                        replacements
                    }
                    Some(_) => vec![dep.to_string()],
                }
            };
            for r in resolved {
                if !depends_on.contains(&r) {
                    depends_on.push(r);
                }
            }
        }
        ticket.depends_on = depends_on;
        ticket.integrates = source
            .integrates
            .iter()
            .map(|i| id_map.get(i.trim()).cloned().unwrap_or_else(|| i.clone()))
            .collect();
        ticket.status = TicketStatus::Queued;
        ticket.worktree_branch = None;
        ticket.milestone_id = Some(milestone_id.clone());
        ticket.scope = scope_id.clone();
        if let Some(scope) = scope_file {
            if ticket.gate_commands.is_empty() {
                ticket.gate_commands = scope.checks.ticket.clone();
            }
        }
        new_ids.push(ticket.id.clone());
        merged.tickets.push(ticket);
    }

    merged.milestones.push(ReleaseMilestone {
        scope: scope_id.clone(),
        id: milestone_id.clone(),
        version: next_version(&dag.milestones),
        label: inc.milestone_label.trim().to_string(),
        required_tickets: new_ids.clone(),
        vision_e2e_passed: false,
        stable_git_tag: None,
        standup_review_artifact: None,
    });

    // Existing queued tickets may be told to wait for new work, never anything else.
    let mut effects = Vec::new();
    for link in &inc.prerequisite_for {
        let new_id = id_map
            .get(link.new_ticket.trim())
            .ok_or_else(|| IncrementError::UnknownPrerequisiteTicket(link.new_ticket.clone()))?;
        let target = dag
            .tickets
            .iter()
            .find(|t| t.id == link.target.trim())
            .ok_or_else(|| IncrementError::UnknownPrerequisiteTicket(link.target.clone()))?;
        if target.status != TicketStatus::Queued {
            return Err(IncrementError::PrerequisiteNotQueued {
                target: target.id.clone(),
                status: target.status.as_str().to_string(),
            });
        }
        crate::planner::wire_prerequisites(
            &mut merged,
            std::slice::from_ref(new_id),
            std::slice::from_ref(&target.id),
            &mut effects,
        )
        .map_err(IncrementError::Wiring)?;
    }

    merged.validate()?;
    let mut findings = lint_increment(&merged, &new_ids);
    if let Some(scope) = scope_file {
        findings.extend(lint_scope(&merged, &new_ids, scope));
    }
    let fatal: Vec<String> = findings
        .into_iter()
        .filter(|f| FATAL_LINT_CODES.contains(&f.code.as_str()))
        .map(|f| format!("{}: {}", f.subject, f.message))
        .collect();
    if !fatal.is_empty() {
        return Err(IncrementError::Lint(fatal.join("; ")));
    }
    Ok(merged)
}

/// The plan lint of the merged DAG, limited to what concerns the new tickets and milestone
/// (the finished work is not judged again).
pub fn lint_increment(merged: &TicketDag, new_ids: &[String]) -> Vec<LintFinding> {
    let mut gates: Vec<String> = Vec::new();
    for command in merged.tickets.iter().flat_map(|t| &t.gate_commands) {
        if !gates.contains(command) {
            gates.push(command.clone());
        }
    }
    let new_milestone = merged.milestones.last().map(|m| m.id.as_str());
    crate::plan_gen::lint_plan(merged, &gates, &HashSet::new())
        .into_iter()
        .filter(|f| {
            f.subject
                .split('+')
                .any(|s| new_ids.iter().any(|n| n == s) || Some(s) == new_milestone)
        })
        .collect()
}

/// `owned_outside_scope`: new tickets of `scope` that own a path outside its `change` paths.
pub fn lint_scope(merged: &TicketDag, new_ids: &[String], scope: &Scope) -> Vec<LintFinding> {
    let mut out = Vec::new();
    for ticket in merged.tickets.iter().filter(|t| new_ids.contains(&t.id)) {
        let outside: Vec<&str> = ticket
            .owned_paths
            .iter()
            .map(String::as_str)
            .filter(|p| !p.trim().is_empty() && !scope.may_change(p))
            .collect();
        if outside.is_empty() {
            continue;
        }
        out.push(LintFinding {
            code: "owned_outside_scope".into(),
            subject: ticket.id.clone(),
            message: crate::prompts::phrase_scoped(
                "plan/lint-messages",
                "owned_outside_scope",
                &[
                    ("scope", scope.id.clone()),
                    ("paths", outside.join(", ")),
                    ("change", scope.change.join(", ")),
                ],
            ),
        });
    }
    out
}

/// `text` with the new release's section appended: "## vX.Y.0: <label>", where `version` is the
/// version the new milestone gets.
pub fn spec_with_addendum(spec: &str, version: &str, label: &str, addendum: &str) -> String {
    let heading = if label.trim().is_empty() {
        format!("## {}", version.trim())
    } else {
        format!("## {}: {}", version.trim(), label.trim())
    };
    let mut out = spec.trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&heading);
    out.push_str("\n\n");
    out.push_str(addendum.trim());
    out.push('\n');
    out
}

/// The record with the increment's checks and decisions added after the earlier ones.
fn record_with(mut record: SpecRecord, decisions: &PlanDecisions) -> SpecRecord {
    let add = decisions.normalized();
    for check in add.checks {
        if !record
            .checks
            .iter()
            .any(|c| c.text.eq_ignore_ascii_case(&check.text))
        {
            record.checks.push(check);
        }
    }
    for decision in add.decisions {
        if !record.decisions.contains(&decision) {
            record.decisions.push(decision);
        }
    }
    record
}

/// Spec file (relative path) and the written addendum and record.
fn write_spec_and_record(
    root: &Path,
    config: &PrismConfig,
    inc: &IncrementPatch,
    version: &str,
) -> Result<String, String> {
    let spec_rel = config.planning.spec_path.clone();
    let spec_file = root.join(&spec_rel);
    if !inc.spec_addendum.trim().is_empty() {
        let current = std::fs::read_to_string(&spec_file).unwrap_or_default();
        let label = match inc.scope.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(id) => {
                let name = crate::scope::load(root, id)
                    .map(|s| s.display_name().to_string())
                    .unwrap_or_else(|_| id.to_string());
                if inc.milestone_label.trim().is_empty() {
                    format!("(scope: {name})")
                } else {
                    format!("{} (scope: {name})", inc.milestone_label.trim())
                }
            }
            None => inc.milestone_label.clone(),
        };
        let text = spec_with_addendum(&current, version, &label, &inc.spec_addendum);
        if let Some(dir) = spec_file.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
        }
        std::fs::write(&spec_file, text)
            .map_err(|e| format!("failed to write {}: {e}", spec_file.display()))?;
    }
    if !inc.decisions.is_empty() {
        record_with(SpecRecord::load(root), &inc.decisions)
            .save(root)
            .map_err(|e| format!("failed to write the spec record: {e}"))?;
    }
    Ok(spec_rel)
}

/// Merge `inc` into the live `dag` and run state: new tickets get run state, a finished run is
/// reopened (earlier milestones stay passed), and the spec and record are written. Shared by the
/// runner (active run) and `apply_increment` (no run). Returns the new ticket ids.
pub(crate) fn apply_to_state(
    root: &Path,
    config: &PrismConfig,
    rs: &mut RunState,
    dag: &mut TicketDag,
    inc: &IncrementPatch,
) -> Result<Vec<String>, String> {
    let scopes = crate::scope::load_all(root);
    let merged = merge_increment_scoped(dag, inc, &scopes).map_err(|e| e.to_string())?;
    let known: HashSet<String> = dag.tickets.iter().map(|t| t.id.clone()).collect();
    // `insert_ticket` gives each new ticket its run state; the DAG it pushes to is a scratch one.
    let mut scratch = merged.clone();
    scratch.tickets.clear();
    let mut new_ids = Vec::new();
    for ticket in merged.tickets.iter().filter(|t| !known.contains(&t.id)) {
        crate::planner::insert_ticket(rs, &mut scratch, ticket.clone(), config, &ticket.id)?;
        new_ids.push(ticket.id.clone());
    }
    // Existing queued tickets that now wait for new work: their run state needs no change.
    let version = next_version(&dag.milestones);
    write_spec_and_record(root, config, inc, &version)?;
    *dag = merged;

    if rs.status == RunStatus::Completed {
        rs.status = RunStatus::Paused;
    }
    // Release acceptance judged the earlier release; it runs again for the new one.
    if rs
        .acceptance
        .as_ref()
        .is_some_and(|a| a.phase == crate::runner::AcceptancePhase::Finished)
    {
        rs.acceptance = None;
    }
    rs.updated_at_epoch_secs = crate::runner::now_epoch_secs_pub();
    Ok(new_ids)
}

/// Add the increment to the project at `root`. With a run active it is queued for the runner
/// (one writer); otherwise the DAG, spec and record are written, the run state is reopened and
/// PRISM's files are committed.
pub fn apply_increment(root: &Path, inc: &IncrementPlan) -> Result<ApplyMode, String> {
    let dag_path = default_dag_path(root);
    let dag = TicketDag::load_from_file(&dag_path).map_err(|e| e.to_string())?;
    // Refuse a bad increment before anything is written or queued.
    let scopes = crate::scope::load_all(root);
    merge_increment_scoped(&dag, &inc.patch, &scopes).map_err(|e| e.to_string())?;

    if active_run_pid(root).is_some() {
        append_inbox_request(
            root,
            &ControlRequest::AppendIncrement {
                increment: inc.patch.clone(),
            },
        )
        .map_err(|e| e.to_string())?;
        return Ok(ApplyMode::Queued);
    }

    let config =
        PrismConfig::load_from_file(root.join("prism.config.toml")).map_err(|e| e.to_string())?;
    let mut dag = dag;
    match load_run_state(root).map_err(|e| e.to_string())? {
        Some(mut rs) => {
            apply_to_state(root, &config, &mut rs, &mut dag, &inc.patch)?;
            dag.save_to_file(&dag_path).map_err(|e| e.to_string())?;
            save_run_state(root, &rs).map_err(|e| e.to_string())?;
        }
        None => {
            let version = next_version(&dag.milestones);
            dag = merge_increment_scoped(&dag, &inc.patch, &scopes).map_err(|e| e.to_string())?;
            write_spec_and_record(root, &config, &inc.patch, &version)?;
            dag.save_to_file(&dag_path).map_err(|e| e.to_string())?;
        }
    }
    let message = format!(
        "plan: add increment \"{}\"",
        inc.patch.milestone_label.trim()
    );
    let commit = crate::import::commit_prism_files_as(root, &config.planning.spec_path, &message)?;
    Ok(ApplyMode::Written { commit })
}

/// Plan an increment for the project whose plan is `dag` (workspace `root`): one outline call that
/// sees the existing plan, one call per new capability area, a test merge into `dag` (what is
/// fatal there is repaired once, else rejected with the reason), the specification section and a
/// budget estimate for the new tickets only. Nothing is written; review the result and pass it to
/// [`apply_increment`]. `working_dir` is where the planner CLI runs; `options` as for
/// [`crate::plan_gen::generate_plan_with`] (stage results are not kept).
#[allow(clippy::too_many_arguments)]
pub fn plan_increment_with<A>(
    config: &PrismConfig,
    adapter: &A,
    root: &Path,
    dag: &TicketDag,
    req: &IncrementRequest,
    working_dir: &Path,
    progress: &(dyn Fn(PlanProgress) + Sync),
    options: &PlanOptions<'_>,
) -> Result<IncrementPlan, PlanGenError>
where
    A: HarnessAdapter + Sync,
{
    plan_increment_cancellable(
        config,
        adapter,
        root,
        dag,
        req,
        working_dir,
        progress,
        options,
        &crate::clone::CancelFlag::new(),
    )
}

/// [`plan_increment_with`] that stops when `cancel` is set: the flag is checked between the
/// planner's stages (before each call), so a call already running finishes first. A cancelled
/// planning returns [`PlanGenError::Cancelled`] and has written nothing.
#[allow(clippy::too_many_arguments)]
pub fn plan_increment_cancellable<A>(
    config: &PrismConfig,
    adapter: &A,
    root: &Path,
    dag: &TicketDag,
    req: &IncrementRequest,
    working_dir: &Path,
    progress: &(dyn Fn(PlanProgress) + Sync),
    options: &PlanOptions<'_>,
    cancel: &crate::clone::CancelFlag,
) -> Result<IncrementPlan, PlanGenError>
where
    A: HarnessAdapter + Sync,
{
    crate::prompts::ensure_files(options.prompt_root);
    crate::design::ensure_files(options.prompt_root);
    crate::prompts::with_root(options.prompt_root, || {
        crate::plan_gen::plan_increment_scoped(
            config,
            adapter,
            root,
            dag,
            req,
            working_dir,
            progress,
            options,
            cancel,
        )
    })
}

/// The project's configuration with the request's harness applied (an explicit harness wins over
/// the planner role's own). Models need no handling here: planning reads them from the request.
pub fn config_for_request(mut config: PrismConfig, req: &IncrementRequest) -> PrismConfig {
    if let Some(harness) = req
        .harness
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
    {
        if config.harness.active != harness {
            config.harness.active = harness.to_string();
            config.harness.binary_path = None;
        }
        if let Some(role) = config.roles.get_mut(crate::runner::PLANNER_ROLE) {
            role.harness = None;
        }
    }
    config
}

/// Plan an increment for the project at `root` (its DAG and prompts), the one entry point the CLI
/// and the desktop app share. `config` is the project's configuration, already adjusted by
/// [`config_for_request`]. With `private_prompts` (a dry run) the prompt templates are populated
/// in a scratch directory when the workspace has none of its own, so nothing is written there.
pub fn plan_workspace_increment<A>(
    root: &Path,
    config: &PrismConfig,
    adapter: &A,
    req: &IncrementRequest,
    progress: &(dyn Fn(PlanProgress) + Sync),
    registry: Option<&dyn crate::agents::HarnessRegistry>,
    private_prompts: bool,
) -> Result<IncrementPlan, String>
where
    A: HarnessAdapter + Sync,
{
    plan_workspace_increment_cancellable(
        root,
        config,
        adapter,
        req,
        progress,
        registry,
        private_prompts,
        &crate::clone::CancelFlag::new(),
    )
}

/// [`plan_workspace_increment`] that stops when `cancel` is set (see [`plan_increment_cancellable`]).
#[allow(clippy::too_many_arguments)]
pub fn plan_workspace_increment_cancellable<A>(
    root: &Path,
    config: &PrismConfig,
    adapter: &A,
    req: &IncrementRequest,
    progress: &(dyn Fn(PlanProgress) + Sync),
    registry: Option<&dyn crate::agents::HarnessRegistry>,
    private_prompts: bool,
    cancel: &crate::clone::CancelFlag,
) -> Result<IncrementPlan, String>
where
    A: HarnessAdapter + Sync,
{
    let dag = TicketDag::load_from_file(default_dag_path(root)).map_err(|e| e.to_string())?;
    let scratch = crate::plan_gen::ScratchDir::create()
        .map_err(|e| format!("failed to create a scratch directory for the planner: {e}"))?;
    let has_own_prompts = root.join(crate::prompts::PROMPTS_REL_DIR).is_dir()
        || root.join(crate::prompts::AGENTS_REL_DIR).is_dir();
    let prompt_root: &Path = if private_prompts && !has_own_prompts {
        scratch.path()
    } else {
        root
    };
    plan_increment_cancellable(
        config,
        adapter,
        root,
        &dag,
        req,
        scratch.path(),
        progress,
        &PlanOptions {
            prompt_root,
            stage_dir: None,
            resume: false,
            registry,
            cancel: Some(cancel),
        },
        cancel,
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn milestone(id: &str, version: &str) -> ReleaseMilestone {
        ReleaseMilestone {
            scope: None,
            id: id.into(),
            version: version.into(),
            label: String::new(),
            required_tickets: Vec::new(),
            vision_e2e_passed: false,
            stable_git_tag: None,
            standup_review_artifact: None,
        }
    }

    #[test]
    fn the_request_harness_overrides_the_project_and_blank_keeps_it() {
        let base = crate::plan_gen::starter_config("claude", "p", "e");
        let kept = config_for_request(
            base.clone(),
            &IncrementRequest {
                harness: Some("  ".into()),
                ..IncrementRequest::default()
            },
        );
        assert_eq!(kept.harness.active, base.harness.active);
        let changed = config_for_request(
            base,
            &IncrementRequest {
                harness: Some(" codex ".into()),
                ..IncrementRequest::default()
            },
        );
        assert_eq!(changed.harness.active, "codex");
    }

    #[test]
    fn versions_and_milestone_ids_continue() {
        assert_eq!(next_version(&[milestone("M1", "v0.1.0")]), "v0.2.0");
        assert_eq!(
            next_version(&[milestone("a", "v1.4.2"), milestone("b", "v1.2.0")]),
            "v1.5.0"
        );
        assert_eq!(next_version(&[]), "v0.1.0");
        assert_eq!(next_milestone_id(&[milestone("M9", "v0.1.0")]), "M10");
        assert_eq!(
            next_milestone_id(&[milestone("first", "v0.1.0")]),
            "M2",
            "no number to continue"
        );
        assert_eq!(
            next_milestone_id(&[milestone("M2", "v0.2.0"), milestone("M3", "v0.1.0")]),
            "M4"
        );
    }

    #[test]
    fn addendum_is_headed_by_the_new_version() {
        let first = spec_with_addendum("# Spec\n\nBody.\n", "v0.2.0", "Search", "Find things.");
        assert!(
            first.ends_with("## v0.2.0: Search\n\nFind things.\n"),
            "{first}"
        );
        let second = spec_with_addendum(&first, "v0.3.0", "Export", "Save things.");
        assert!(second.contains("## v0.3.0: Export"), "{second}");
        assert!(second.contains("# Spec\n\nBody."), "{second}");
    }
}
