use crate::config::ModelsConfig;
use crate::harness::validate_model_selection;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketStatus {
    Queued,
    InProgress,
    InQa,
    Verified,
    Blocked,
    /// A human-assigned ticket whose worktree is ready and waits for `prism ticket submit`. Not
    /// terminal and not blocked: the run carries on with other tickets.
    AwaitingHuman,
    /// Retired by the planner: split into replacement tickets. Terminal; never scheduled, and it
    /// never blocks a dependent or a milestone.
    Superseded,
}

impl TicketStatus {
    /// True for a ticket that needs no further work (`verified` or `superseded`).
    pub fn is_done(&self) -> bool {
        matches!(self, TicketStatus::Verified | TicketStatus::Superseded)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            TicketStatus::Queued => "queued",
            TicketStatus::InProgress => "in_progress",
            TicketStatus::InQa => "in_qa",
            TicketStatus::Verified => "verified",
            TicketStatus::Blocked => "blocked",
            TicketStatus::AwaitingHuman => "awaiting_human",
            TicketStatus::Superseded => "superseded",
        }
    }
}

/// Who does a ticket's implementation work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assignee {
    /// The model in the ticket's `model_assignment` (the default).
    #[default]
    Model,
    /// A person: PRISM prepares the worktree and waits for `prism ticket submit`; QA, the required
    /// commands, the merge gate and the merge still run as for any ticket.
    Human,
}

impl Assignee {
    pub fn as_str(&self) -> &'static str {
        match self {
            Assignee::Model => "model",
            Assignee::Human => "human",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelAssignment {
    /// Assigned model identifier (defaults to smallest capable, e.g., "claude-haiku").
    pub model: String,
    /// Human-readable explanation shown on Kanban card hover.
    pub rationale: String,
    /// True if manually reassigned by the user (e.g., promoting a project skeleton to Sonnet).
    #[serde(default)]
    pub user_override: bool,
    /// Estimated or actual active context tokens for this slice.
    #[serde(default)]
    pub context_tokens: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseMilestone {
    pub id: String,
    pub version: String,
    pub label: String,
    /// Ticket IDs that must reach Verified before this user-usable release lands.
    pub required_tickets: Vec<String>,
    /// True once Vision E2E / E2E gates pass and the commit is tagged for Stable Launch mode.
    #[serde(default)]
    pub vision_e2e_passed: bool,
    pub stable_git_tag: Option<String>,
    /// Optional path to the generated automated stand-up review reel artifact.
    #[serde(default)]
    pub standup_review_artifact: Option<String>,
    /// The scope this milestone belongs to (`.prism/scopes/<id>.toml`); none for unscoped work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub id: String,
    pub title: String,
    pub description: String,
    pub status: TicketStatus,
    /// IDs of tickets that must be Verified before this ticket can start.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Architectural layers impacted by this thin vertical slice (for the Separation of Concerns Matrix).
    /// At least two distinct layers (never entirely inside one); reaching the output/UI/contract layer is preferred.
    pub layers_impacted: Vec<String>,
    /// Current state ID inside the Implementation State Machine.
    pub implementation_state: String,
    pub model_assignment: ModelAssignment,
    /// Isolated git worktree branch name (e.g., "prism/slice-02-tile-renderer").
    pub worktree_branch: Option<String>,
    /// Optional milestone ID this ticket contributes to.
    pub milestone_id: Option<String>,
    /// Who implements the ticket: the assigned model (default) or a human.
    #[serde(default)]
    pub assignee: Assignee,
    /// What must be true for the slice to be done (at most 3), each verifiable by an end-to-end
    /// test through the real user-facing surface.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acceptance_criteria: Vec<String>,
    /// Files and directories the slice expects to create or modify, so slices that run in
    /// parallel do not collide.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owned_paths: Vec<String>,
    /// Checks this slice owns (planner-written). When present they replace the merge-gate
    /// state's `required_commands` for this ticket's review step; the full gate still runs
    /// before the merge and at the milestone.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::cmdspec::de_commands"
    )]
    pub gate_commands: Vec<String>,
    /// Names of [`TicketDag::prerequisites`] this slice cannot be built without. While one is
    /// missing on this computer the ticket waits for the person instead of failing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// The part this slice plays in the plan's structure (see [`TicketKind`]).
    #[serde(default, skip_serializing_if = "TicketKind::is_default")]
    pub kind: TicketKind,
    /// For an integration slice: IDs of the component slices it wires into the shell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub integrates: Vec<String>,
    /// The scope this ticket works in (equal to its milestone's); none for unscoped work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The flow (state machine) this ticket runs: a key of `[state_machines.flows]`. None runs the
    /// default flow, `[state_machines.implementation]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<String>,
    /// The domain pack this ticket belongs to (e.g. `sv`); none for ordinary software work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Optional prompt pieces the planner switched on for this ticket: `setup` (how to register a setup command),
    /// `pack:<id>` (a domain pack's text). Unknown values (an old `nav`) are ignored.
    /// Everything else in a prompt follows from state PRISM already has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompt_flags: Vec<String>,
}

impl Ticket {
    /// The planner switched prompt piece `flag` on for this ticket (`setup`, `pack:<id>`).
    pub fn has_prompt_flag(&self, flag: &str) -> bool {
        self.prompt_flags.iter().any(|f| f.trim() == flag)
    }
}

/// The part a slice plays in the plan's structure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketKind {
    /// Creates the structure: module/crate layout, shell, registration points, test harnesses.
    Skeleton,
    /// Builds one capability or UI component in its own files, proved through its public surface.
    Component,
    /// Wires a batch of finished components into the shell and carries the end-to-end test.
    Integration,
    /// A thin end-to-end slice (the default; right for small projects).
    #[default]
    Vertical,
}

impl TicketKind {
    pub fn is_default(&self) -> bool {
        *self == TicketKind::Vertical
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            TicketKind::Skeleton => "skeleton",
            TicketKind::Component => "component",
            TicketKind::Integration => "integration",
            TicketKind::Vertical => "vertical",
        }
    }

    /// Lenient parse of the planner's word (`integrate` and `shell` are accepted); unknown or
    /// empty words give the default.
    pub fn from_word(word: &str) -> Self {
        match word.trim().to_ascii_lowercase().as_str() {
            "skeleton" | "walking_skeleton" => TicketKind::Skeleton,
            "component" => TicketKind::Component,
            "integration" | "integrate" => TicketKind::Integration,
            _ => TicketKind::Vertical,
        }
    }
}

/// A tool that must already be installed on the computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prerequisite {
    pub name: String,
    /// Command that exits 0 when the tool is present.
    #[serde(default)]
    pub check: String,
    /// One plain sentence telling a non-developer how to get it.
    #[serde(default)]
    pub install_hint: String,
}

/// The scaffold a plan chose (see `.prism/scaffolds/README.md`) and the values of its parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaffoldChoice {
    /// Folder name of the scaffold under `.prism/scaffolds/`.
    pub id: String,
    /// Why the planner chose it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Parameter values by name (the scaffold declares names, types and defaults).
    #[serde(default)]
    pub parameters: std::collections::BTreeMap<String, serde_json::Value>,
}

/// The layout the plan fixed once for the whole project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conventions {
    #[serde(default)]
    pub source_roots: Vec<String>,
    #[serde(default)]
    pub module_naming: String,
    #[serde(default)]
    pub test_location: String,
    #[serde(default)]
    pub test_naming: String,
    #[serde(default)]
    pub entry_points: Vec<String>,
    /// Files many slices touch; tickets that own one must be ordered by dependency.
    #[serde(default)]
    pub shared_files: Vec<String>,
    /// The files where a new capability area is registered (a module list, a command table):
    /// the scaffold's registration points. Empty when the plan has no scaffold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registration_points: Vec<String>,
    /// Globs of the end-to-end test files PRISM's gate lint scans (the real-app tests, never the
    /// component-harness ones). Empty: the lint fails and asks for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub e2e_test_globs: Vec<String>,
    /// Patterns that must not appear in those files (they mean a fake of the app is driven).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub e2e_forbidden_patterns: Vec<String>,
    /// Milestone `app_smoke` command: launches the real built app and writes a screenshot to
    /// `{screenshot}`. Empty: no smoke check unless `[runner].app_smoke` is set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_smoke: String,
    /// The UI guide of this project, as a path inside the checkout (the scaffold's copy, for
    /// example `docs/ui-guide.md`). Empty: no guide of its own; see `[design]` in
    /// `prism.config.toml` and [`crate::design`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ui_guide: String,
}

impl Conventions {
    pub fn is_empty(&self) -> bool {
        self == &Conventions::default()
    }
}

/// How wide a plan can run: see [`TicketDag::plan_stats`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanStats {
    pub slices: usize,
    pub skeleton: usize,
    pub component: usize,
    pub integration: usize,
    pub vertical: usize,
    /// Slices on the longest dependency chain.
    pub critical_path: usize,
    pub waves: usize,
    pub max_wave_width: usize,
    pub average_wave_width: f64,
}

impl PlanStats {
    /// One line for the plan summary.
    pub fn describe(&self) -> String {
        format!(
            "{} slices ({} skeleton, {} component, {} integration, {} vertical); critical path {}; {} wave(s), widest {}, average {:.1}",
            self.slices,
            self.skeleton,
            self.component,
            self.integration,
            self.vertical,
            self.critical_path,
            self.waves,
            self.max_wave_width,
            self.average_wave_width
        )
    }
}

/// The layout number of the committed project files this build writes (`"prism_format"` at the
/// top of `.prism/tickets-dag.json`). A file without one is read as this number.
pub const PRISM_FORMAT: u32 = 1;

/// The project's format number against this build's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatVersion {
    /// No number in the file: treated as the current format.
    Missing,
    /// Written by this version.
    Current,
    /// Written by an older version; opened as it is, the number is replaced on the next save.
    Older(u32),
    /// Written by a newer PRISM than this one: must not be opened for writing.
    Newer(u32),
}

/// What the plan file at `path` says about its format. An unreadable or unparseable file is
/// `Missing` here; loading it reports that problem itself.
pub fn plan_format_at(path: &Path) -> FormatVersion {
    let n = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| v.get("prism_format").and_then(|n| n.as_u64()));
    match n {
        None => FormatVersion::Missing,
        Some(n) => {
            let n = u32::try_from(n).unwrap_or(u32::MAX);
            match n.cmp(&PRISM_FORMAT) {
                std::cmp::Ordering::Equal => FormatVersion::Current,
                std::cmp::Ordering::Less => FormatVersion::Older(n),
                std::cmp::Ordering::Greater => FormatVersion::Newer(n),
            }
        }
    }
}

/// The refusal shown for a project made by a newer PRISM.
pub fn newer_format_message(n: u32) -> String {
    format!("This project was made by a newer PRISM (format {n}). Update PRISM to open it.")
}

/// Err with the refusal when the project at `root` was made by a newer PRISM. Reads only.
pub fn check_project_format(root: &Path) -> Result<(), String> {
    for p in [
        root.join(".prism").join("tickets-dag.json"),
        root.join("tickets-dag.json"),
    ] {
        if let FormatVersion::Newer(n) = plan_format_at(&p) {
            return Err(newer_format_message(n));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketDag {
    pub project_id: String,
    pub project_name: String,
    /// What the product is and who it is for (at most two sentences), written by the planner and
    /// given to every agent. Older plans have none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project_summary: String,
    /// Workspace domain profile: "ui_ux_app" | "cli_script" | "tui_app" | "library_full_repo" | "library_spec_only".
    #[serde(default)]
    pub domain_profile: Option<String>,
    /// Ordered high-level architectural layers (columns in the Vertical Slices Matrix).
    /// Example: ["Database / FS", "PDF Parser", "Core Logic", "UI / Interaction"].
    pub architectural_layers: Vec<String>,
    /// The designated output/interaction layer name(s) that every vertical slice should reach.
    pub output_layers: Vec<String>,
    pub tickets: Vec<Ticket>,
    #[serde(default)]
    pub milestones: Vec<ReleaseMilestone>,
    /// Idempotent, project-local commands PRISM runs once in every new worktree before its first
    /// dispatch and in the milestone checkout (install project dependencies, generate code).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::cmdspec::de_commands"
    )]
    pub setup_commands: Vec<String>,
    /// Tools that must already be installed (`prism doctor` checks them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prerequisites: Vec<Prerequisite>,
    /// Build output, caches and bytecode of the chosen stack, written into the project's
    /// `.gitignore` next to PRISM's own entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore_patterns: Vec<String>,
    /// The layout convention the plan fixed.
    #[serde(default, skip_serializing_if = "Conventions::is_empty")]
    pub conventions: Conventions,
    /// The project scaffold PRISM generates deterministically before any agent works. Older
    /// plans have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scaffold: Option<ScaffoldChoice>,
}

#[derive(Debug, Error)]
pub enum DagLoadError {
    #[error("failed to read ticket DAG file '{path}': {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse ticket DAG JSON '{path}': {source}")]
    Parse {
        path: String,
        #[source]
        source: serde_json::Error,
    },
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DagError {
    #[error("architectural_layers must not be empty")]
    EmptyArchitecturalLayers,
    #[error("output_layers must not be empty")]
    EmptyOutputLayers,
    #[error("output layer '{0}' is not listed in architectural_layers")]
    UnknownOutputLayer(String),
    #[error("duplicate ticket id '{0}'")]
    DuplicateTicketId(String),
    #[error("ticket '{ticket}' depends on unknown ticket '{dependency}'")]
    UnknownDependency { ticket: String, dependency: String },
    #[error("cycle detected in ticket DAG involving '{0}'")]
    CycleDetected(String),
    #[error("ticket '{ticket}' references unknown architectural layer '{layer}'")]
    UnknownLayer { ticket: String, layer: String },
    #[error("ticket '{0}' lives entirely in one layer: every slice (except a skeleton) must impact at least two architectural layers")]
    SingleLayerSlice(String),
    #[error("ticket '{ticket}' uses disallowed or unavailable model '{model}': {reason}")]
    DisallowedModel {
        ticket: String,
        model: String,
        reason: String,
    },
}

impl TicketDag {
    /// The project summary agents are given: the planner's, or the project name for plans that
    /// have none.
    pub fn summary_for_prompts(&self) -> &str {
        let summary = self.project_summary.trim();
        if summary.is_empty() {
            self.project_name.trim()
        } else {
            summary
        }
    }

    /// Resolve the workspace `domain_profile` with `"ui_ux_app"` as the default.
    pub fn resolved_domain_profile(&self) -> &str {
        self.domain_profile
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("ui_ux_app")
    }

    /// Atomically save a TicketDag JSON file to disk with pretty formatting. The file always
    /// starts with `"prism_format"`, the number of the layout this build writes.
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), DagLoadError> {
        let path_ref = path.as_ref();
        let display = path_ref.display().to_string();
        let serialized =
            serde_json::to_string_pretty(self).map_err(|source| DagLoadError::Parse {
                path: display.clone(),
                source,
            })?;
        let serialized = match serialized.strip_prefix("{\n") {
            Some(rest) => format!("{{\n  \"prism_format\": {PRISM_FORMAT},\n{rest}"),
            None => serialized,
        };
        // Temp file + rename: a concurrent reader never sees a truncated or half-written DAG.
        crate::fs_util::atomic_write(path_ref, format!("{serialized}\n").as_bytes()).map_err(
            |source| DagLoadError::Io {
                path: display,
                source,
            },
        )
    }

    /// Load a TicketDag JSON file from disk.
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, DagLoadError> {
        let path_ref = path.as_ref();
        let display = path_ref.display().to_string();
        let raw = std::fs::read_to_string(path_ref).map_err(|source| DagLoadError::Io {
            path: display.clone(),
            source,
        })?;
        serde_json::from_str(&raw).map_err(|source| DagLoadError::Parse {
            path: display,
            source,
        })
    }

    /// Programmatic structural validation: checks layers, IDs, dependencies, acyclicity, and vertical-slice invariant.
    pub fn validate(&self) -> Result<(), DagError> {
        if self.architectural_layers.is_empty() {
            return Err(DagError::EmptyArchitecturalLayers);
        }
        if self.output_layers.is_empty() {
            return Err(DagError::EmptyOutputLayers);
        }

        let mut by_id: HashMap<&str, &Ticket> = HashMap::new();
        let known_layers: HashSet<&str> = self
            .architectural_layers
            .iter()
            .map(|s| s.as_str())
            .collect();

        for output_layer in &self.output_layers {
            if !known_layers.contains(output_layer.as_str()) {
                return Err(DagError::UnknownOutputLayer(output_layer.clone()));
            }
        }

        for t in &self.tickets {
            if by_id.insert(t.id.as_str(), t).is_some() {
                return Err(DagError::DuplicateTicketId(t.id.clone()));
            }
            for layer in &t.layers_impacted {
                if !known_layers.contains(layer.as_str()) {
                    return Err(DagError::UnknownLayer {
                        ticket: t.id.clone(),
                        layer: layer.clone(),
                    });
                }
            }
            // No slice is developed entirely inside one layer (a skeleton lays the structure of
            // all of them). Reaching an output layer is preferred, not required (plan lint).
            if t.kind != TicketKind::Skeleton {
                let distinct: HashSet<&str> = t.layers_impacted.iter().map(|l| l.trim()).collect();
                if distinct.len() < 2 {
                    return Err(DagError::SingleLayerSlice(t.id.clone()));
                }
            }
        }

        for t in &self.tickets {
            for dep in &t.depends_on {
                if !by_id.contains_key(dep.as_str()) {
                    return Err(DagError::UnknownDependency {
                        ticket: t.id.clone(),
                        dependency: dep.clone(),
                    });
                }
            }
        }

        // Cycle check via topological wave computation
        self.compute_parallel_waves()?;
        Ok(())
    }

    /// Programmatic structural validation PLUS deterministic `[models]` policy enforcement.
    /// Rejects any ticket whose model (after logical tier alias resolution) is denied, not
    /// allowed by `[models].allowed`, or absent from the effective selectable model pool.
    pub fn validate_with_policy(
        &self,
        models_config: &ModelsConfig,
        discovered_or_effective_models: &[String],
    ) -> Result<(), DagError> {
        self.validate()?;
        let effective_pool = models_config.compute_effective_pool(discovered_or_effective_models);
        for ticket in &self.tickets {
            if let Err(err) = validate_model_selection(
                models_config,
                &effective_pool,
                crate::config::split_harness_model(&ticket.model_assignment.model).1,
            ) {
                return Err(DagError::DisallowedModel {
                    ticket: ticket.id.clone(),
                    model: ticket.model_assignment.model.clone(),
                    reason: err.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Returns all Queued tickets whose dependencies are all Verified (safe to spawn in parallel
    /// worktrees). A `superseded` dependency never blocks: its replacements carry the work.
    pub fn ready_tickets(&self) -> Vec<&Ticket> {
        self.ready_tickets_except(&HashSet::new())
    }

    /// [`Self::ready_tickets`] without the tickets of the switched-off scopes in `off`.
    pub fn ready_tickets_except(&self, off: &HashSet<String>) -> Vec<&Ticket> {
        let verified: HashSet<&str> = self
            .tickets
            .iter()
            .filter(|t| t.status.is_done())
            .map(|t| t.id.as_str())
            .collect();

        self.tickets
            .iter()
            .filter(|t| {
                t.status == TicketStatus::Queued
                    && t.depends_on.iter().all(|d| verified.contains(d.as_str()))
                    && t.scope.as_ref().is_none_or(|s| !off.contains(s))
            })
            .collect()
    }

    /// Groups tickets into execution waves (Wave 0, Wave 1, ...) for the Gantt / Dependency Timeline view.
    pub fn compute_parallel_waves(&self) -> Result<Vec<Vec<String>>, DagError> {
        let mut in_degree: HashMap<&str, usize> = HashMap::new();
        let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();

        for t in &self.tickets {
            in_degree.insert(t.id.as_str(), t.depends_on.len());
            for dep in &t.depends_on {
                dependents
                    .entry(dep.as_str())
                    .or_default()
                    .push(t.id.as_str());
            }
        }

        let mut waves: Vec<Vec<String>> = Vec::new();
        let mut processed = 0usize;

        while processed < self.tickets.len() {
            let mut current_wave: Vec<&str> = in_degree
                .iter()
                .filter(|(_, &deg)| deg == 0)
                .map(|(&id, _)| id)
                .collect();
            current_wave.sort_unstable();

            if current_wave.is_empty() {
                let stuck = in_degree
                    .keys()
                    .next()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                return Err(DagError::CycleDetected(stuck));
            }

            for &id in &current_wave {
                in_degree.remove(id);
                if let Some(children) = dependents.get(id) {
                    for &child in children {
                        if let Some(deg) = in_degree.get_mut(child) {
                            *deg -= 1;
                        }
                    }
                }
            }

            processed += current_wave.len();
            waves.push(current_wave.into_iter().map(String::from).collect());
        }

        Ok(waves)
    }

    /// Counts and parallelism of the plan: slices by kind, critical-path length, waves and
    /// wave widths. `None` when the dependencies form a cycle.
    pub fn plan_stats(&self) -> Option<PlanStats> {
        let waves = self.compute_parallel_waves().ok()?;
        let count = |k: TicketKind| self.tickets.iter().filter(|t| t.kind == k).count();
        let max_wave_width = waves.iter().map(Vec::len).max().unwrap_or(0);
        let average_wave_width = if waves.is_empty() {
            0.0
        } else {
            self.tickets.len() as f64 / waves.len() as f64
        };
        Some(PlanStats {
            slices: self.tickets.len(),
            skeleton: count(TicketKind::Skeleton),
            component: count(TicketKind::Component),
            integration: count(TicketKind::Integration),
            vertical: count(TicketKind::Vertical),
            // The longest dependency chain has one slice per wave.
            critical_path: waves.len(),
            waves: waves.len(),
            max_wave_width,
            average_wave_width,
        })
    }

    /// True when every ticket is `verified` or `superseded`.
    pub fn all_tickets_done(&self) -> bool {
        self.tickets.iter().all(|t| t.status.is_done())
    }

    /// The run status a project has before any run state exists on this computer (a fresh copy
    /// of a project). Everything it needs is in the committed plan: ticket statuses and each
    /// milestone's `vision_e2e_passed`. Every ticket done and every milestone passed is
    /// `Completed`; some ticket done is `Paused` (Resume carries on); otherwise `Idle`.
    pub fn initial_run_status(&self) -> crate::runner::RunStatus {
        use crate::runner::RunStatus;
        if self.tickets.is_empty() {
            RunStatus::Idle
        } else if self.all_tickets_done() && self.all_milestones_passed() {
            RunStatus::Completed
        } else if self.tickets.iter().any(|t| t.status.is_done()) {
            RunStatus::Paused
        } else {
            RunStatus::Idle
        }
    }

    /// True when every milestone that has required tickets has passed its end-to-end check.
    pub fn all_milestones_passed(&self) -> bool {
        self.milestones
            .iter()
            .all(|m| m.required_tickets.is_empty() || m.vision_e2e_passed)
    }

    /// True when all of a milestone's required tickets are done and at least one is `verified`.
    pub fn milestone_ready_for_e2e(&self, milestone: &ReleaseMilestone) -> bool {
        let status_of = |id: &str| self.tickets.iter().find(|t| t.id == id).map(|t| t.status);
        !milestone.required_tickets.is_empty()
            && milestone
                .required_tickets
                .iter()
                .all(|id| status_of(id).is_some_and(|s| s.is_done()))
            && milestone
                .required_tickets
                .iter()
                .any(|id| status_of(id) == Some(TicketStatus::Verified))
    }

    /// Deterministic git worktree branch name for a ticket.
    pub fn worktree_branch_for(ticket_id: &str) -> String {
        let clean: String = ticket_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        format!("prism/wt-{clean}")
    }
}

/// Files a slice may always change whatever its `owned_paths` say: PRISM's own bookkeeping under
/// `.prism/` and the lockfiles package managers rewrite as a side effect of installing or building
/// (matched by file name at any depth).
pub const ALWAYS_ALLOWED_PREFIXES: &[&str] = &[".prism/"];
/// File names (any folder) a slice may change without owning them.
pub const ALWAYS_ALLOWED_FILE_NAMES: &[&str] = &[
    "Cargo.lock",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "bun.lockb",
    "poetry.lock",
    "uv.lock",
    "Pipfile.lock",
    "go.sum",
    "composer.lock",
    "Gemfile.lock",
];

/// Whether `rel` (forward slashes) is inside what `owned` names: the same file, a folder above it
/// (`src/a` or `src/a/`) or a glob (`*`, `?`, `**`) that matches it.
pub fn owned_path_covers(owned: &str, rel: &str) -> bool {
    let owned = owned.trim().trim_start_matches("./");
    if owned.is_empty() {
        return false;
    }
    let folder = owned.trim_end_matches('/');
    if rel == folder || rel.starts_with(&format!("{folder}/")) {
        return true;
    }
    crate::real_app::glob_matches(owned, rel)
}

/// The files of `touched` that lie outside `owned_paths` and are not always allowed. Empty
/// `owned_paths` constrain nothing.
pub fn outside_owned_paths(owned_paths: &[String], touched: &[String]) -> Vec<String> {
    if owned_paths.iter().all(|p| p.trim().is_empty()) {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for rel in touched {
        let rel = rel.trim().trim_start_matches("./");
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let allowed = ALWAYS_ALLOWED_PREFIXES.iter().any(|p| rel.starts_with(p))
            || ALWAYS_ALLOWED_FILE_NAMES.contains(&name)
            || owned_paths.iter().any(|o| owned_path_covers(o, rel));
        if !allowed && !out.iter().any(|x| x == rel) {
            out.push(rel.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ticket(id: &str, deps: Vec<&str>, layers: Vec<&str>, status: TicketStatus) -> Ticket {
        Ticket {
            scope: None,
            flow: None,
            domain: None,
            prompt_flags: Vec::new(),
            id: id.into(),
            title: format!("Ticket {id}"),
            description: "Thin vertical slice".into(),
            status,
            depends_on: deps.into_iter().map(String::from).collect(),
            layers_impacted: layers.into_iter().map(String::from).collect(),
            implementation_state: "make_it_red".into(),
            model_assignment: ModelAssignment {
                model: "claude-haiku".into(),
                rationale: "Small bounded slice".into(),
                user_override: false,
                context_tokens: 32_000,
            },
            worktree_branch: Some(TicketDag::worktree_branch_for(id)),
            milestone_id: Some("v0.2".into()),
            assignee: Assignee::Model,
            acceptance_criteria: Vec::new(),
            owned_paths: Vec::new(),
            gate_commands: Vec::new(),
            requires: Vec::new(),
            kind: Default::default(),
            integrates: Vec::new(),
        }
    }

    #[test]
    fn owned_paths_bound_the_files_a_slice_may_change() {
        let owned = vec![
            "src/a/".to_string(),
            "docs/x.md".to_string(),
            "web/**/*.tsx".to_string(),
        ];
        let touched: Vec<String> = [
            "src/a/one.rs",
            "src/a/deep/two.rs",
            "docs/x.md",
            "web/ui/page.tsx",
            "Cargo.lock",
            "app/package-lock.json",
            ".prism/notes.md",
            "src/b/three.rs",
            "src/ab.rs",
            "web/ui/page.css",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            outside_owned_paths(&owned, &touched),
            vec!["src/b/three.rs", "src/ab.rs", "web/ui/page.css"]
        );
        assert!(outside_owned_paths(&[], &touched).is_empty());
    }

    #[test]
    fn computes_parallel_waves_and_ready_tickets() {
        let dag = TicketDag {
            project_id: "folio".into(),
            project_name: "Folio".into(),
            project_summary: String::new(),
            domain_profile: Some("ui_ux_app".into()),
            architectural_layers: vec!["FS".into(), "Parser".into(), "UI".into()],
            output_layers: vec!["UI".into()],
            tickets: vec![
                sample_ticket("T01", vec![], vec!["FS", "UI"], TicketStatus::Verified),
                sample_ticket(
                    "T02",
                    vec!["T01"],
                    vec!["FS", "Parser", "UI"],
                    TicketStatus::Queued,
                ),
                sample_ticket(
                    "T03",
                    vec!["T01"],
                    vec!["Parser", "UI"],
                    TicketStatus::Queued,
                ),
                sample_ticket(
                    "T04",
                    vec!["T02", "T03"],
                    vec!["FS", "UI"],
                    TicketStatus::Queued,
                ),
            ],
            milestones: vec![],
            conventions: Default::default(),
            prerequisites: Vec::new(),
            ignore_patterns: Vec::new(),
            scaffold: None,
            setup_commands: Vec::new(),
        };

        dag.validate().unwrap();
        let waves = dag.compute_parallel_waves().unwrap();
        assert_eq!(
            waves,
            vec![
                vec!["T01".to_string()],
                vec!["T02".to_string(), "T03".to_string()],
                vec!["T04".to_string()],
            ]
        );

        let ready_ids: Vec<&str> = dag.ready_tickets().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ready_ids, vec!["T02", "T03"]);
    }

    fn dag_with(layers: Vec<&str>, kind: TicketKind) -> TicketDag {
        let mut ticket = sample_ticket("T01", vec![], layers, TicketStatus::Queued);
        ticket.kind = kind;
        TicketDag {
            project_id: "p".into(),
            project_name: "P".into(),
            project_summary: String::new(),
            domain_profile: None,
            architectural_layers: vec!["DB".into(), "Core".into(), "UI".into()],
            output_layers: vec!["UI".into()],
            tickets: vec![ticket],
            milestones: vec![],
            conventions: Default::default(),
            prerequisites: Vec::new(),
            ignore_patterns: Vec::new(),
            scaffold: None,
            setup_commands: Vec::new(),
        }
    }

    #[test]
    fn rejects_a_ticket_that_lives_in_one_layer_whatever_its_kind() {
        for kind in [
            TicketKind::Vertical,
            TicketKind::Component,
            TicketKind::Integration,
        ] {
            assert_eq!(
                dag_with(vec!["DB"], kind).validate().unwrap_err(),
                DagError::SingleLayerSlice("T01".into()),
                "{kind:?}"
            );
        }
        // The same layer twice is still one layer.
        assert_eq!(
            dag_with(vec!["UI", "UI"], TicketKind::Vertical)
                .validate()
                .unwrap_err(),
            DagError::SingleLayerSlice("T01".into())
        );
    }

    #[test]
    fn accepts_two_layers_without_an_output_layer_and_a_single_layer_skeleton() {
        // Reaching the user-facing layer is a preference (plan lint), not a rule.
        assert!(dag_with(vec!["DB", "Core"], TicketKind::Component)
            .validate()
            .is_ok());
        assert!(dag_with(vec!["DB", "Core"], TicketKind::Vertical)
            .validate()
            .is_ok());
        assert!(dag_with(vec!["Core"], TicketKind::Skeleton)
            .validate()
            .is_ok());
    }

    #[test]
    fn rejects_empty_or_unknown_output_layers() {
        let empty_out = TicketDag {
            project_id: "p".into(),
            project_name: "P".into(),
            project_summary: String::new(),
            domain_profile: None,
            architectural_layers: vec!["DB".into(), "UI".into()],
            output_layers: vec![],
            tickets: vec![],
            milestones: vec![],
            conventions: Default::default(),
            prerequisites: Vec::new(),
            ignore_patterns: Vec::new(),
            scaffold: None,
            setup_commands: Vec::new(),
        };
        assert_eq!(
            empty_out.validate().unwrap_err(),
            DagError::EmptyOutputLayers
        );

        let unknown_out = TicketDag {
            project_id: "p".into(),
            project_name: "P".into(),
            project_summary: String::new(),
            domain_profile: None,
            architectural_layers: vec!["DB".into(), "UI".into()],
            output_layers: vec!["CLI".into()],
            tickets: vec![],
            milestones: vec![],
            conventions: Default::default(),
            prerequisites: Vec::new(),
            ignore_patterns: Vec::new(),
            scaffold: None,
            setup_commands: Vec::new(),
        };
        assert_eq!(
            unknown_out.validate().unwrap_err(),
            DagError::UnknownOutputLayer("CLI".into())
        );
    }

    #[test]
    fn a_milestone_waits_for_its_integration_slices_and_stats_count_kinds() {
        let mut dag = TicketDag {
            project_id: "p".into(),
            project_name: "P".into(),
            project_summary: String::new(),
            domain_profile: None,
            architectural_layers: vec!["Core".into()],
            output_layers: vec!["Core".into()],
            tickets: vec![
                sample_ticket("C", vec![], vec!["Core"], TicketStatus::Verified),
                sample_ticket("I", vec!["C"], vec!["Core"], TicketStatus::Queued),
            ],
            milestones: vec![ReleaseMilestone {
                scope: None,
                id: "m".into(),
                version: "v0.1.0".into(),
                label: "m".into(),
                required_tickets: vec!["C".into(), "I".into()],
                vision_e2e_passed: false,
                stable_git_tag: None,
                standup_review_artifact: None,
            }],
            setup_commands: vec![],
            prerequisites: vec![],
            ignore_patterns: vec![],
            scaffold: None,
            conventions: Conventions::default(),
        };
        dag.tickets[0].kind = TicketKind::Component;
        dag.tickets[1].kind = TicketKind::Integration;
        dag.tickets[1].integrates = vec!["C".into()];
        assert!(!dag.milestone_ready_for_e2e(&dag.milestones[0]));
        dag.tickets[1].status = TicketStatus::Verified;
        assert!(dag.milestone_ready_for_e2e(&dag.milestones[0]));
        let stats = dag.plan_stats().unwrap();
        assert_eq!(
            (stats.component, stats.integration, stats.critical_path),
            (1, 1, 2)
        );
        // A plan file without `kind` is a vertical plan.
        let old: Ticket = serde_json::from_str(
            r#"{"id":"A","title":"t","description":"d","status":"queued","layers_impacted":["Core"],
            "implementation_state":"x","model_assignment":{"model":"m","rationale":""},
            "worktree_branch":null,"milestone_id":null}"#,
        )
        .unwrap();
        assert_eq!(old.kind, TicketKind::Vertical);
    }

    #[test]
    fn rejects_cycle() {
        let dag = TicketDag {
            project_id: "p".into(),
            project_name: "P".into(),
            project_summary: String::new(),
            domain_profile: None,
            architectural_layers: vec!["UI".into(), "FS".into()],
            output_layers: vec!["UI".into()],
            tickets: vec![
                sample_ticket("T01", vec!["T02"], vec!["FS", "UI"], TicketStatus::Queued),
                sample_ticket("T02", vec!["T01"], vec!["FS", "UI"], TicketStatus::Queued),
            ],
            milestones: vec![],
            conventions: Default::default(),
            prerequisites: Vec::new(),
            ignore_patterns: Vec::new(),
            scaffold: None,
            setup_commands: Vec::new(),
        };
        assert!(matches!(
            dag.validate().unwrap_err(),
            DagError::CycleDetected(_)
        ));
    }

    #[test]
    fn project_summary_falls_back_to_the_project_name_for_older_plans() {
        let old: TicketDag = serde_json::from_str(
            r#"{"project_id":"p","project_name":"Old Plan","architectural_layers":[],"output_layers":[],"tickets":[]}"#,
        )
        .unwrap();
        assert_eq!(old.summary_for_prompts(), "Old Plan");
        let mut new = old.clone();
        new.project_summary = "  Counts lines for developers.  ".into();
        assert_eq!(new.summary_for_prompts(), "Counts lines for developers.");
        assert!(!serde_json::to_string(&old)
            .unwrap()
            .contains("project_summary"));
    }
}
