use prism_core::config::ModelsConfig;
use prism_core::plan_gen::{
    apply_project_setup, write_project_workspace, GeneratedPlan, PlanProgress, PlanRequest,
    PlanningCall, ProjectFiles, ProjectSetup, ScratchDir, DEFAULT_PLAN_PARALLELISM,
};
pub use prism_core::LaunchMode;
use prism_core::{
    active_run_pid, assign_ticket as core_assign_ticket, clear_shutdown_request, events_log_path,
    post_board_comment as core_post_board_comment, read_board, record_event, request_shutdown,
    resolve_milestone_block, submit_ticket as core_submit_ticket, terminate_all_children,
    BoardEntry, RunnerError, TestStrategy, TokenUsage,
};
use prism_core::{
    build_tts_adapter, check_model_endpoint as core_check_model_endpoint, default_manifest_path,
    generate_milestone_review, init_run_state_from_workspace,
    launch_workspace_app as core_launch_workspace_app, load_run_state, request_pause_run,
    resolve_model_catalog, resolve_model_catalog_cached_or_configured, resolve_ticket_escalation,
    save_run_state, validate_model_selection, AgentSignal, CliHarnessAdapter, CliPlaywrightAdapter,
    CurlHttpProbeClient, HarnessAdapter, HarnessInvocation, LaunchConfig, LaunchResult,
    ModelCatalog, ModelCheckReport, PrismConfig, RunEvent, RunState, RunStatus, RunnerOptions,
    ShellCommandRunner, StandupReviewConfig, TicketDag, TicketStatus,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager, State};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QueuedFeedbackItem {
    pub id: String,
    pub ticket_id: String,
    pub message: String,
    pub source: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanningChatResponse {
    pub model: String,
    pub harness: String,
    pub summary: String,
    pub signal: Option<AgentSignal>,
    pub raw_output: String,
    pub dispatched_feedback_ids: Vec<String>,
    pub updated_queue: Vec<QueuedFeedbackItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigSummary {
    pub active_harness: String,
    pub default_planning_model: String,
    pub default_execution_model: String,
    pub theme: String,
    pub chrome_budget_px: u32,
    pub available_models: Vec<String>,
    pub model_aliases: HashMap<String, String>,
    pub models_verified: bool,
    pub models_from_cache: bool,
    pub models_updated_at_epoch_secs: u64,
    pub model_probe_warnings: Vec<String>,
    pub context_limits: HashMap<String, usize>,
    pub standup_review: StandupReviewConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    pub workspace_root: String,
    pub dag_path: String,
    pub dag: TicketDag,
    pub waves: Vec<Vec<String>>,
    pub ready_ticket_ids: Vec<String>,
    pub launch_mode: LaunchMode,
    pub active_stable_tag: Option<String>,
    pub config: ConfigSummary,
    pub feedback_queue: Vec<QueuedFeedbackItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceSummary {
    pub workspace_root: String,
    pub project_id: String,
    pub project_name: String,
    pub active_phase: String,
    pub verified_tickets: usize,
    pub total_tickets: usize,
    pub last_modified_epoch_secs: u64,
    pub active_harness: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProjectRequest {
    pub workspace_root: String,
    pub project_id: String,
    pub project_name: String,
    pub harness: String,
    pub planning_model: String,
    #[serde(default)]
    pub execution_model: Option<String>,
    pub skills: Vec<String>,
    pub mcp_servers: Vec<String>,
    pub generic_prompt_due_diligence: bool,
    pub prd_markdown: String,
    pub dag: TicketDag,
    #[serde(default)]
    pub qa_required_commands: Option<Vec<String>>,
    #[serde(default)]
    pub launch_config: Option<LaunchConfig>,
    /// `e2e_only` (default) or `tdd`.
    #[serde(default)]
    pub test_strategy: TestStrategy,
    /// The wizard's explicit "Run without asking me for permission" choice.
    #[serde(default)]
    pub run_without_asking: bool,
    #[serde(default)]
    pub e2e_vision_model: Option<String>,
    #[serde(default)]
    pub advisor_model: Option<String>,
    /// Workflow template the implementation flow comes from (default: the test strategy's flow).
    #[serde(default)]
    pub workflow: Option<String>,
    /// Values for the template's parameters; unset ones default to the plan's gate commands.
    #[serde(default)]
    pub workflow_params: BTreeMap<String, Vec<String>>,
    /// Planner calls that produced the plan; their token usage is recorded in the new workspace.
    #[serde(default)]
    pub planning_calls: Vec<PlanningCall>,
    /// The planner's proposed spending cap; kept with the workspace so Settings can still apply it.
    #[serde(default)]
    pub budget: Option<prism_core::budget::BudgetProposal>,
    /// The cap the person approved in the wizard (`-1` = unlimited); written to the new
    /// workspace's config. Unset: no cap is written.
    #[serde(default)]
    pub run_cap_usd: Option<f64>,
    /// The checks, edge-case decisions and clarifications the person confirmed in the wizard.
    #[serde(default)]
    pub spec_record: Option<prism_core::decisions::SpecRecord>,
    /// The project folder already exists and is being imported: it keeps its files, its
    /// specification goes where nothing is, and the project dossier is written next to the plan.
    #[serde(default)]
    pub import: bool,
    /// With `import`: the repo-relative folders or globs the scan was limited to.
    #[serde(default)]
    pub import_paths: Vec<String>,
    /// With `import`: the scope (`.prism/scopes/<id>.toml` of the folder) the plan was made for.
    #[serde(default)]
    pub import_scope: Option<String>,
}

/// The wizard's brief (see [`prism_core::plan_gen::PlanRequest`]).
pub type GenerateProjectPlanRequest = PlanRequest;

/// The generated plan (see [`prism_core::plan_gen::GeneratedPlan`]).
pub type GeneratedProjectPlan = GeneratedPlan;

/// Name of the Tauri event carrying [`PlanProgressEvent`]s while a plan is generated.
pub const PLAN_PROGRESS_EVENT: &str = "plan-progress";

/// One progress step of a plan generation, with a ready-to-show sentence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanProgressEvent {
    pub message: String,
    pub progress: PlanProgress,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentSpecFile {
    pub name: String,
    pub relative_path: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceFileEntry {
    pub relative_path: String,
    pub name: String,
    pub language: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceFileContent {
    pub relative_path: String,
    pub language: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitStatusEntry {
    pub code: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitDiffLine {
    pub kind: String,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitDiffFile {
    pub path: String,
    pub lines: Vec<GitDiffLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitDiffReport {
    pub branch: String,
    pub status_entries: Vec<GitStatusEntry>,
    pub diff_files: Vec<GitDiffFile>,
    pub stable_tags: Vec<String>,
}

#[derive(Debug, Clone)]
struct WorkspaceRuntimeState {
    launch_mode: LaunchMode,
    feedback_queue: Vec<QueuedFeedbackItem>,
}

impl Default for WorkspaceRuntimeState {
    fn default() -> Self {
        Self {
            launch_mode: LaunchMode::Stable,
            feedback_queue: Vec::new(),
        }
    }
}

/// The app's shared state. Cloning is cheap (a shared pointer), so a command can hand its
/// own copy to a worker thread.
#[derive(Clone)]
pub struct AppState(Arc<AppStateInner>);

impl std::ops::Deref for AppState {
    type Target = AppStateInner;
    fn deref(&self) -> &AppStateInner {
        &self.0
    }
}

pub struct AppStateInner {
    active_workspace_root: Mutex<PathBuf>,
    known_workspaces: Mutex<Vec<PathBuf>>,
    runtime_by_workspace: Mutex<HashMap<PathBuf, WorkspaceRuntimeState>>,
    pause_flags: Mutex<HashMap<PathBuf, Arc<AtomicBool>>>,
    /// One lock per workspace for the commands that read, change and write its files, so two of
    /// them (now on separate worker threads) cannot interleave. Never held across a runner spawn.
    mutation_locks: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

impl AppState {
    pub fn new(workspace_root: PathBuf) -> Self {
        let mut runtime_map = HashMap::new();
        runtime_map.insert(
            workspace_root.clone(),
            WorkspaceRuntimeState {
                launch_mode: LaunchMode::Stable,
                feedback_queue: Vec::new(),
            },
        );
        Self(Arc::new(AppStateInner {
            active_workspace_root: Mutex::new(workspace_root.clone()),
            known_workspaces: Mutex::new(vec![workspace_root]),
            runtime_by_workspace: Mutex::new(runtime_map),
            pause_flags: Mutex::new(HashMap::new()),
            mutation_locks: Mutex::new(HashMap::new()),
        }))
    }

    /// The lock that serialises read-modify-write commands on one workspace.
    fn mutation_lock(&self, root: &Path) -> Arc<Mutex<()>> {
        let mut locks = self
            .mutation_locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        locks.entry(root.to_path_buf()).or_default().clone()
    }

    fn resolve_root(&self, workspace_root: Option<String>) -> Result<PathBuf, String> {
        match workspace_root {
            Some(p) if !p.trim().is_empty() => Ok(PathBuf::from(p.trim())),
            _ => self
                .active_workspace_root
                .lock()
                .map(|g| g.clone())
                .map_err(|_| "failed to lock active_workspace_root".to_string()),
        }
    }

    fn runtime_snapshot(
        &self,
        root: &Path,
    ) -> Result<(LaunchMode, Vec<QueuedFeedbackItem>), String> {
        let map = self
            .runtime_by_workspace
            .lock()
            .map_err(|_| "failed to lock runtime_by_workspace".to_string())?;
        let state = map.get(root).cloned().unwrap_or_default();
        Ok((state.launch_mode, state.feedback_queue))
    }
}

pub fn resolve_workspace_root() -> PathBuf {
    if let Ok(env_ws) = std::env::var("PRISM_WORKSPACE") {
        let trimmed = env_ws.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_dir() {
                return p;
            }
        }
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join(".prism").join("tickets-dag.json").exists() {
        return cwd;
    }
    if let Some(parent) = cwd.parent() {
        if parent.join(".prism").join("tickets-dag.json").exists() {
            return parent.to_path_buf();
        }
    }
    cwd
}

pub fn build_workspace_snapshot(
    workspace_root: &Path,
    dag_override: Option<&Path>,
    launch_mode: LaunchMode,
    feedback_queue: Vec<QueuedFeedbackItem>,
) -> Result<WorkspaceSnapshot, String> {
    let dag_path = match dag_override {
        Some(p) => p.to_path_buf(),
        None => workspace_root.join(".prism").join("tickets-dag.json"),
    };

    let dag = TicketDag::load_from_file(&dag_path).map_err(|e| e.to_string())?;
    dag.validate().map_err(|e| e.to_string())?;
    let waves = dag.compute_parallel_waves().map_err(|e| e.to_string())?;
    let scopes_off = prism_core::scope::disabled_ids(workspace_root);
    let ready_ticket_ids: Vec<String> = dag
        .ready_tickets_except(&scopes_off)
        .into_iter()
        .map(|t| t.id.clone())
        .collect();

    let active_stable_tag = dag
        .milestones
        .iter()
        .rev()
        .find(|m| m.vision_e2e_passed && m.stable_git_tag.is_some())
        .and_then(|m| m.stable_git_tag.clone());

    let config = load_config_summary(workspace_root);

    Ok(WorkspaceSnapshot {
        workspace_root: workspace_root.display().to_string(),
        dag_path: dag_path.display().to_string(),
        dag,
        waves,
        ready_ticket_ids,
        launch_mode,
        active_stable_tag,
        config,
        feedback_queue,
    })
}

fn load_config_summary(workspace_root: &Path) -> ConfigSummary {
    let config_path = workspace_root.join("prism.config.toml");
    let cfg = PrismConfig::load_from_file(&config_path).unwrap_or_else(|_| default_prism_config());
    let catalog = resolve_model_catalog_cached_or_configured(workspace_root, &cfg);
    let standup_review = cfg.standup_review_config();

    ConfigSummary {
        active_harness: cfg.harness.active,
        default_planning_model: cfg.planning.default_model,
        default_execution_model: cfg.planning.default_execution_model,
        theme: cfg.ui.theme,
        chrome_budget_px: cfg.ui.chrome_budget_px,
        available_models: catalog.effective_models,
        model_aliases: catalog.aliases,
        models_verified: catalog.verified,
        models_from_cache: catalog.from_cache,
        models_updated_at_epoch_secs: catalog.updated_at_epoch_secs,
        model_probe_warnings: catalog.warnings,
        context_limits: cfg.context_limits,
        standup_review,
    }
}

/// The only context limit a new project starts with. Per-model limits are the owner's to add;
/// no model names are written into a project that did not choose them.
fn default_context_limits() -> HashMap<String, usize> {
    let mut context_limits = HashMap::new();
    context_limits.insert("default".into(), 100_000);
    context_limits
}

fn resolve_prism_binary() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let sibling = parent.join(format!("prism{}", std::env::consts::EXE_SUFFIX));
            if sibling.is_file() {
                return sibling;
            }
            if let Some(target_dir) = parent.parent() {
                for profile in ["release", "debug"] {
                    let cand = target_dir
                        .join(profile)
                        .join(format!("prism{}", std::env::consts::EXE_SUFFIX));
                    if cand.is_file() {
                        return cand;
                    }
                }
            }
        }
    }
    if let Some(found) =
        prism_core::find_executable_in_path_env("prism", std::env::var_os("PATH").as_deref())
    {
        return found;
    }
    PathBuf::from("prism")
}

/// Neutral model defaults: no aliases to anybody's own models and no endpoints. A workspace's
/// own `prism.config.toml` supplies them.
fn default_models_config() -> ModelsConfig {
    ModelsConfig::default()
}

/// The configuration shown for a workspace that has none yet: the core's neutral starter
/// configuration (Claude Code, the stronger model for planning, the faster one for execution), nothing machine- or person-specific.
fn default_prism_config() -> PrismConfig {
    let mut cfg = prism_core::default_starter_config();
    cfg.context_limits = default_context_limits();
    cfg.standup_review = Some(StandupReviewConfig::default());
    cfg
}

pub fn summarize_workspace(
    workspace_root: &Path,
    is_active: bool,
) -> Result<WorkspaceSummary, String> {
    let dag_path = workspace_root.join(".prism").join("tickets-dag.json");
    let dag = TicketDag::load_from_file(&dag_path).map_err(|e| e.to_string())?;
    let total_tickets = dag.tickets.len();
    let verified_tickets = dag.tickets.iter().filter(|t| t.status.is_done()).count();

    let active_phase = if total_tickets > 0 && verified_tickets == total_tickets {
        "Verified".to_string()
    } else if dag.tickets.iter().any(|t| t.status == TicketStatus::InQa) {
        "QA & Verification".to_string()
    } else if dag
        .tickets
        .iter()
        .any(|t| t.status == TicketStatus::InProgress)
    {
        "Implementation".to_string()
    } else {
        "Planning".to_string()
    };

    let last_modified_epoch_secs = std::fs::metadata(&dag_path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let cfg = load_config_summary(workspace_root);

    Ok(WorkspaceSummary {
        workspace_root: workspace_root.display().to_string(),
        project_id: dag.project_id,
        project_name: dag.project_name,
        active_phase,
        verified_tickets,
        total_tickets,
        last_modified_epoch_secs,
        active_harness: cfg.active_harness,
        is_active,
    })
}

pub fn initialize_project_workspace(
    req: &CreateProjectRequest,
) -> Result<WorkspaceSnapshot, String> {
    initialize_project_workspace_with_template(req, None)
}

pub fn initialize_project_workspace_with_template(
    req: &CreateProjectRequest,
    template_root: Option<&Path>,
) -> Result<WorkspaceSnapshot, String> {
    if req.workspace_root.trim().is_empty() {
        return Err("workspace_root must not be empty".into());
    }
    if req.project_name.trim().is_empty() {
        return Err("project_name must not be empty".into());
    }
    req.dag.validate().map_err(|e| e.to_string())?;

    let root = PathBuf::from(req.workspace_root.trim());
    // An import reads the folder as it is before PRISM writes anything into it.
    let dossier = if req.import {
        prism_core::import::check_importable(&root, false)?;
        prism_core::import::check_clean_tree(&root)?;
        Some(prism_core::import::scan_with(
            &root,
            &prism_core::import::scan_options_for(
                &root,
                &req.import_paths,
                req.import_scope.as_deref(),
            )?,
        )?)
    } else {
        // A new project in an existing repository: the same rule as an import.
        prism_core::import::check_clean_tree(&root)?;
        None
    };
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;

    // Start from the neutral starter configuration, never from the open project's endpoints,
    // aliases or models (the template workspace only supplies agent spec files), then apply the
    // wizard's choices; the implementation machine always comes from the test strategy.
    let mut cfg = default_prism_config();
    cfg.harness.skills = req.skills.clone();
    cfg.harness.mcp_servers = req.mcp_servers.clone();
    cfg.planning.generic_prompt_due_diligence = req.generic_prompt_due_diligence;
    if cfg.models.is_none() {
        cfg.models = Some(default_models_config());
    }
    let execution_model = req
        .execution_model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| cfg.planning.default_execution_model.clone());
    apply_project_setup(
        &mut cfg,
        &ProjectSetup {
            harness: req.harness.trim().to_string(),
            planning_model: req.planning_model.trim().to_string(),
            execution_model,
            e2e_vision_model: req.e2e_vision_model.clone(),
            advisor_model: req.advisor_model.clone(),
            test_strategy: req.test_strategy,
            run_without_asking: req.run_without_asking,
        },
        req.qa_required_commands.as_deref().unwrap_or(&[]),
    );

    if dossier.is_some() {
        cfg.planning.spec_path = prism_core::import::spec_path(&root);
    }
    let chosen_workflow = match req
        .workflow
        .as_deref()
        .map(str::trim)
        .filter(|w| !w.is_empty())
    {
        Some(id) => {
            let user_dir = prism_core::workflow::default_user_dir();
            let template = prism_core::workflow::load(&root, user_dir.as_deref(), id)
                .map_err(|e| e.to_string())?;
            let gate = req.qa_required_commands.clone().unwrap_or_default();
            let values =
                prism_core::workflow::resolve_params(&template.spec, &req.workflow_params, &gate)
                    .map_err(|e| e.to_string())?;
            prism_core::workflow::apply_to_config(&mut cfg, &template, &values)
                .map_err(|e| e.to_string())?;
            prism_core::workflow::write_agent_files(&root, &template).map_err(|e| e.to_string())?;
            Some((template, values, gate))
        }
        None => None,
    };

    let fresh_repository = !root.join(".git").exists();
    write_project_workspace(
        &root,
        &cfg,
        &ProjectFiles {
            spec_markdown: &req.prd_markdown,
            dag: &req.dag,
            launch_config: req.launch_config.as_ref(),
            planning_calls: &req.planning_calls,
            agent_template_root: template_root,
            spec_record: req.spec_record.as_ref(),
            approved_by: Some("wizard"),
            // One commit for the whole new project, after the budget files below.
            defer_initial_commit: fresh_repository,
        },
    )
    .map_err(|e| e.to_string())?;
    if let Some(dossier) = &dossier {
        prism_core::import::write_dossier(&root, dossier)?;
        prism_core::import::ensure_prism_ignores(&root);
    }
    if let Some((template, values, gate)) = &chosen_workflow {
        prism_core::workflow::record_applied(&root, &template.spec.id, gate, values)
            .map_err(|e| e.to_string())?;
    }
    prism_core::budget::ensure_defaults_file(&root);
    if let Some(proposal) = &req.budget {
        prism_core::budget::store_proposal(&root, proposal)?;
    }
    // The person's own choice in the wizard (Approve cap, an edited amount, or Unlimited).
    if let Some(cap) = req.run_cap_usd {
        prism_core::budget::set_cap(&root, cap)?;
    }
    // The project ends with one commit of PRISM's files (new repository or existing one):
    // tickets branch from it, so their worktrees hold the specification.
    if fresh_repository {
        prism_core::import::ensure_prism_ignores(&root);
        prism_core::plan_gen::commit_initial_workspace(
            &root,
            prism_core::import::CREATE_COMMIT_MESSAGE,
        )
        .map_err(|e| e.to_string())?;
    } else if root.join(".git").exists() {
        prism_core::import::ensure_prism_ignores(&root);
        let message = if dossier.is_some() {
            prism_core::import::IMPORT_COMMIT_MESSAGE
        } else {
            prism_core::import::CREATE_COMMIT_MESSAGE
        };
        prism_core::import::commit_prism_files_as(&root, &cfg.planning.spec_path, message)?;
    }

    build_workspace_snapshot(&root, None, LaunchMode::Stable, vec![])
}

pub fn load_full_prism_config(workspace_root: &Path) -> Result<PrismConfig, String> {
    let config_path = workspace_root.join("prism.config.toml");
    if config_path.is_file() {
        PrismConfig::load_from_file(&config_path).map_err(|e| e.to_string())
    } else {
        Ok(default_prism_config())
    }
}

pub fn save_full_prism_config(workspace_root: &Path, config: &PrismConfig) -> Result<(), String> {
    if config.harness.active.trim().is_empty() {
        return Err("harness.active must not be empty".into());
    }
    if config.state_machines.planning.states.is_empty() {
        return Err("planning state machine must have at least one state".into());
    }
    if config.state_machines.implementation.states.is_empty() {
        return Err("implementation state machine must have at least one state".into());
    }
    let config_path = workspace_root.join("prism.config.toml");
    config.save_to_file(&config_path).map_err(|e| e.to_string())
}

pub fn read_agent_spec_files(workspace_root: &Path) -> Result<Vec<AgentSpecFile>, String> {
    let agents_dir = workspace_root.join(".prism").join("agents");
    if !agents_dir.is_dir() {
        return Ok(vec![]);
    }
    let mut specs = Vec::new();
    let entries = std::fs::read_dir(&agents_dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let relative_path = format!(".prism/agents/{name}");
        let content = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        specs.push(AgentSpecFile {
            name,
            relative_path,
            content,
        });
    }
    specs.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(specs)
}

/// Normalised form of a workspace-relative path as the UI shows it.
fn display_relative(workspace_root: &Path, resolved: &Path, fallback: &str) -> String {
    workspace_root
        .canonicalize()
        .ok()
        .and_then(|root| resolved.strip_prefix(root).ok().map(Path::to_path_buf))
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| fallback.trim().replace('\\', "/"))
}

pub fn write_agent_spec_file(
    workspace_root: &Path,
    relative_path: &str,
    content: &str,
) -> Result<AgentSpecFile, String> {
    let rel = prism_core::fs_util::safe_relative_path(relative_path)
        .ok_or_else(|| format!("unsafe path traversal rejected: {relative_path}"))?;
    let normalized = rel.to_string_lossy().replace('\\', "/");
    if !normalized.starts_with(".prism/agents/") || !normalized.ends_with(".md") {
        return Err(format!(
            "agent spec path must be under .prism/agents/*.md, got '{normalized}'"
        ));
    }
    if content.trim().is_empty() {
        return Err("agent spec content must not be empty".into());
    }

    // Symlinks are resolved: a link under `.prism/agents` must not lead out of the workspace.
    let full_path = prism_core::fs_util::resolve_workspace_path(workspace_root, &normalized, true)?;
    if let Some(parent) = full_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&full_path, content).map_err(|e| e.to_string())?;
    let name = full_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    Ok(AgentSpecFile {
        name,
        relative_path: normalized,
        content: content.to_string(),
    })
}

fn infer_language(path: &Path) -> String {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" => "javascript",
        "json" => "json",
        "toml" => "ini",
        "md" => "markdown",
        "css" => "css",
        "html" => "html",
        "yml" | "yaml" => "yaml",
        _ => "plaintext",
    }
    .to_string()
}

pub fn collect_workspace_files(workspace_root: &Path) -> Result<Vec<WorkspaceFileEntry>, String> {
    const IGNORED_DIRS: &[&str] = &[
        ".git",
        "node_modules",
        "target",
        "dist",
        "test-results",
        "playwright-report",
    ];
    const MAX_FILES: usize = 200;

    let mut files = Vec::new();
    let mut stack = vec![workspace_root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if !IGNORED_DIRS.contains(&file_name.as_str()) {
                    stack.push(path);
                }
            } else if path.is_file() {
                if let Ok(rel) = path.strip_prefix(workspace_root) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    files.push(WorkspaceFileEntry {
                        relative_path: rel_str,
                        name: file_name,
                        language: infer_language(&path),
                        size_bytes,
                    });
                    if files.len() >= MAX_FILES {
                        break;
                    }
                }
            }
        }
        if files.len() >= MAX_FILES {
            break;
        }
    }

    files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(files)
}

/// Read a text file of the workspace. The path is resolved through symbolic links and must stay
/// inside the workspace root.
pub fn read_workspace_file_safe(
    workspace_root: &Path,
    relative_path: &str,
) -> Result<WorkspaceFileContent, String> {
    let full_path =
        prism_core::fs_util::resolve_workspace_path(workspace_root, relative_path, false)?;
    if !full_path.is_file() {
        return Err(format!("file not found: {relative_path}"));
    }
    let content = std::fs::read_to_string(&full_path).map_err(|e| e.to_string())?;
    Ok(WorkspaceFileContent {
        relative_path: display_relative(workspace_root, &full_path, relative_path),
        language: infer_language(&full_path),
        content,
    })
}

/// Largest picture the editor will read from a project (5 MiB).
pub const MAX_WORKSPACE_IMAGE_BYTES: u64 = 5 * 1024 * 1024;

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// The picture type a file's first bytes announce, when it is one the editor shows.
fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Read a picture of the workspace as a `data:` URL for the document editor. The path is resolved
/// through symbolic links and must stay inside the workspace root; only PNG, JPEG, GIF and WebP
/// files are returned (by extension and by their first bytes, so a renamed text file or an SVG
/// is refused), and nothing over [`MAX_WORKSPACE_IMAGE_BYTES`].
pub fn read_workspace_image_safe(
    workspace_root: &Path,
    relative_path: &str,
) -> Result<String, String> {
    use std::io::Read;
    let full_path =
        prism_core::fs_util::resolve_workspace_path(workspace_root, relative_path, false)?;
    let ext = full_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        return Err(format!(
            "not a picture the editor can show: {relative_path}"
        ));
    }
    let meta = std::fs::metadata(&full_path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(format!("file not found: {relative_path}"));
    }
    if meta.len() > MAX_WORKSPACE_IMAGE_BYTES {
        return Err(format!(
            "picture is too large to show ({} bytes, the limit is {MAX_WORKSPACE_IMAGE_BYTES})",
            meta.len()
        ));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&full_path)
        .map_err(|e| e.to_string())?
        .take(MAX_WORKSPACE_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_WORKSPACE_IMAGE_BYTES {
        return Err("picture is too large to show".to_string());
    }
    let mime = sniff_image_mime(&bytes)
        .ok_or_else(|| format!("not a picture the editor can show: {relative_path}"))?;
    Ok(format!("data:{mime};base64,{}", base64_encode(&bytes)))
}

/// Write a text file of the workspace. The path is resolved through symbolic links and must stay
/// inside the workspace root; `.git/` and `.prism/state/` are never written.
pub fn write_workspace_file_safe(
    workspace_root: &Path,
    relative_path: &str,
    content: &str,
) -> Result<WorkspaceFileContent, String> {
    let full_path =
        prism_core::fs_util::resolve_workspace_path(workspace_root, relative_path, true)?;
    if let Some(parent) = full_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&full_path, content).map_err(|e| e.to_string())?;
    Ok(WorkspaceFileContent {
        relative_path: display_relative(workspace_root, &full_path, relative_path),
        language: infer_language(&full_path),
        content: content.to_string(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StandupReviewNarrationDto {
    pub ticket_id: String,
    pub audio_path: String,
    pub engine: String,
    pub voice: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StandupReviewReportDto {
    pub milestone_id: String,
    pub version: String,
    pub video_path: String,
    pub review_manifest_path: String,
    pub covered_tickets: Vec<String>,
    pub narration_tracks: Vec<StandupReviewNarrationDto>,
}

pub fn generate_workspace_standup_review(
    workspace_root: &Path,
    milestone_id: &str,
    manifest_override: Option<&str>,
) -> Result<StandupReviewReportDto, String> {
    let cfg = load_full_prism_config(workspace_root)?;
    let standup_cfg = cfg.standup_review_config();
    let dag_path = workspace_root.join(".prism").join("tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&dag_path).map_err(|e| e.to_string())?;
    let version = dag
        .milestones
        .iter()
        .find(|m| m.id == milestone_id)
        .map(|m| m.version.clone())
        .unwrap_or_else(|| "v0.1.0".into());
    let manifest_path = match manifest_override {
        Some(p) if !p.trim().is_empty() => {
            let candidate = PathBuf::from(p.trim());
            if candidate.is_absolute() {
                candidate
            } else {
                workspace_root.join(candidate)
            }
        }
        _ => default_manifest_path(workspace_root, &standup_cfg, milestone_id),
    };
    let tts = build_tts_adapter(&standup_cfg.tts_engine).map_err(|e| e.to_string())?;
    let playwright = CliPlaywrightAdapter::default();
    let report = generate_milestone_review(
        workspace_root,
        &standup_cfg,
        &dag,
        milestone_id,
        &manifest_path,
        &playwright,
        tts.as_ref(),
    )
    .map_err(|e| e.to_string())?;

    // Goes through the inbox while a run is active: the runner is the only writer of the DAG.
    prism_core::runner::record_standup_artifact(
        workspace_root,
        &dag_path,
        &mut dag,
        milestone_id,
        &report.review_artifact_rel,
    )
    .map_err(|e| e.to_string())?;

    Ok(StandupReviewReportDto {
        milestone_id: report.milestone_id,
        version,
        video_path: report.review_artifact_rel,
        review_manifest_path: report.manifest_path.display().to_string(),
        covered_tickets: report.covered_tickets,
        narration_tracks: report
            .narration_tracks
            .into_iter()
            .map(|t| StandupReviewNarrationDto {
                ticket_id: t.ticket_id,
                audio_path: t.audio_path,
                engine: report.tts_engine.clone(),
                voice: report.tts_voice.clone(),
            })
            .collect(),
    })
}

fn parse_unified_diff(raw_diff: &str) -> Vec<GitDiffFile> {
    let mut files: Vec<GitDiffFile> = Vec::new();
    let mut current: Option<GitDiffFile> = None;
    let mut old_line: usize = 0;
    let mut new_line: usize = 0;

    for line in raw_diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(prev) = current.take() {
                files.push(prev);
            }
            let path = rest
                .split_whitespace()
                .nth(1)
                .map(|p| p.trim_start_matches("b/").to_string())
                .unwrap_or_else(|| rest.to_string());
            current = Some(GitDiffFile {
                path,
                lines: Vec::new(),
            });
            continue;
        }
        if line.starts_with("index ") || line.starts_with("--- ") || line.starts_with("+++ ") {
            continue;
        }
        if line.starts_with("@@ ") {
            // Parse @@ -old,count +new,count @@
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 {
                old_line = parts[1]
                    .trim_start_matches('-')
                    .split(',')
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(1);
                new_line = parts[2]
                    .trim_start_matches('+')
                    .split(',')
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(1);
            }
            continue;
        }
        if let Some(ref mut file) = current {
            if let Some(added) = line.strip_prefix('+') {
                file.lines.push(GitDiffLine {
                    kind: "added".into(),
                    old_line: None,
                    new_line: Some(new_line),
                    content: added.to_string(),
                });
                new_line += 1;
            } else if let Some(removed) = line.strip_prefix('-') {
                file.lines.push(GitDiffLine {
                    kind: "removed".into(),
                    old_line: Some(old_line),
                    new_line: None,
                    content: removed.to_string(),
                });
                old_line += 1;
            } else if let Some(ctx) = line.strip_prefix(' ') {
                file.lines.push(GitDiffLine {
                    kind: "context".into(),
                    old_line: Some(old_line),
                    new_line: Some(new_line),
                    content: ctx.to_string(),
                });
                old_line += 1;
                new_line += 1;
            }
        }
    }

    if let Some(prev) = current {
        files.push(prev);
    }
    files
}

pub fn collect_git_diff_report(workspace_root: &Path) -> Result<GitDiffReport, String> {
    // All reads are in-process (libgit2): no `git` child process per poll, and no index lock
    // that a run's own commits and merges could contend for.
    use prism_core::gitread;

    let branch = gitread::current_branch(workspace_root).unwrap_or_else(|_| "detached".into());

    let status_entries: Vec<GitStatusEntry> = gitread::status_entries(workspace_root, false)
        .unwrap_or_default()
        .into_iter()
        .map(|e| GitStatusEntry {
            code: e.code.trim().to_string(),
            path: e.path,
        })
        .collect();

    let diff_raw = gitread::diff_workdir_patch(workspace_root).unwrap_or_default();
    let diff_files = parse_unified_diff(&diff_raw);

    let cfg = load_full_prism_config(workspace_root).unwrap_or_else(|_| default_prism_config());
    let pattern = format!("{}*", cfg.git.stable_tag_prefix);
    let stable_tags: Vec<String> =
        gitread::tags_newest_first(workspace_root, &pattern).unwrap_or_default();

    Ok(GitDiffReport {
        branch,
        status_entries,
        diff_files,
        stable_tags,
    })
}

pub fn list_workspace_models(workspace_root: &Path, refresh: bool) -> Result<ModelCatalog, String> {
    list_workspace_models_for_harness(workspace_root, refresh, None)
}

/// The configuration with the harness the caller asked to look at (if any) made active.
fn config_for_harness(
    workspace_root: &Path,
    harness_override: Option<&str>,
) -> Result<PrismConfig, String> {
    let mut cfg = load_full_prism_config(workspace_root)?;
    if let Some(h) = harness_override.map(str::trim).filter(|s| !s.is_empty()) {
        if cfg.harness.active != h {
            cfg.harness.active = h.to_string();
            cfg.harness.binary_path = None;
        }
    }
    Ok(cfg)
}

/// Where a model list is cached. The project keeps one cache for the tool it is set to use;
/// the lists of the other installed tools (shown by the model picker) live beside it, so asking
/// for them never replaces the project's own list.
fn model_cache_root(workspace_root: &Path, harness_override: Option<&str>) -> PathBuf {
    let Some(h) = harness_override.map(str::trim).filter(|s| !s.is_empty()) else {
        return workspace_root.to_path_buf();
    };
    let own = load_full_prism_config(workspace_root)
        .map(|c| c.harness.active)
        .unwrap_or_default();
    if own == h {
        return workspace_root.to_path_buf();
    }
    let safe: String = h
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    workspace_root
        .join(".prism")
        .join("cache")
        .join("harness")
        .join(safe)
}

/// The models PRISM already knows (the cache when there is one, the configured ones otherwise);
/// never runs the harness or touches the network.
pub fn cached_workspace_models(
    workspace_root: &Path,
    harness_override: Option<&str>,
) -> Result<ModelCatalog, String> {
    let cfg = config_for_harness(workspace_root, harness_override)?;
    Ok(resolve_model_catalog_cached_or_configured(
        &model_cache_root(workspace_root, harness_override),
        &cfg,
    ))
}

pub fn list_workspace_models_for_harness(
    workspace_root: &Path,
    refresh: bool,
    harness_override: Option<&str>,
) -> Result<ModelCatalog, String> {
    let cfg = config_for_harness(workspace_root, harness_override)?;
    let cache_root = model_cache_root(workspace_root, harness_override);
    if !refresh {
        let cached = resolve_model_catalog_cached_or_configured(&cache_root, &cfg);
        if cached.from_cache {
            return Ok(cached);
        }
        // Looking at a folder is reading: with no PRISM project in it, discovery (which keeps
        // its result in the folder) waits for an explicit refresh; the configured models show.
        if !workspace_root.join("prism.config.toml").is_file() {
            return Ok(cached);
        }
    }
    let prism_bin = resolve_prism_binary();
    let adapter = CliHarnessAdapter::from_prism_config_cli_only(&cfg, prism_bin)
        .map_err(|e| e.to_string())?;
    let http_client = CurlHttpProbeClient::default();
    Ok(resolve_model_catalog(
        &cache_root,
        &cfg,
        &adapter,
        &http_client,
        refresh,
    ))
}

pub fn load_or_init_workspace_run_state(workspace_root: &Path) -> Result<RunState, String> {
    prism_core::check_project_format(workspace_root)?;
    if let Some(mut existing) = load_run_state(workspace_root).map_err(|e| e.to_string())? {
        prism_core::pack_ui::prune_approved_alerts(&mut existing.pack_alerts, workspace_root);
        return Ok(existing);
    }
    let cfg = load_full_prism_config(workspace_root)?;
    let dag_path = workspace_root.join(".prism").join("tickets-dag.json");
    let dag = TicketDag::load_from_file(&dag_path).map_err(|e| e.to_string())?;
    init_run_state_from_workspace(workspace_root, &dag, &dag_path, &cfg, 2)
        .map_err(|e| e.to_string())
}

pub fn dispatch_workspace_planning_chat(
    workspace_root: &Path,
    prompt: &str,
    queued_items: &[QueuedFeedbackItem],
    context_kind: Option<&str>,
    import_dir: Option<&Path>,
    import_paths: &[String],
    import_scope: Option<&str>,
) -> Result<PlanningChatResponse, String> {
    let cfg = load_full_prism_config(workspace_root)?;
    let dag_path = workspace_root.join(".prism").join("tickets-dag.json");
    let domain_profile = TicketDag::load_from_file(&dag_path)
        .ok()
        .map(|d| d.resolved_domain_profile().to_string())
        .unwrap_or_else(|| "ui_ux_app".to_string());

    // The planning chat runs as role `planner`: that role's harness and model.
    let planner = prism_core::planner_agent(&cfg);
    let planning_model = planner.pair.model.clone();

    let spec_rel = match context_kind {
        Some("setup_wizard") | Some("discovery") => ".prism/agents/discovery-grill-me.md",
        _ => ".prism/agents/slice-planner.md",
    };
    // Prompt text comes from the workspace's files (`plan/chat.md` and the role instructions).
    let spec_content =
        prism_core::prompts::read_agent_spec(workspace_root, spec_rel).unwrap_or_default();
    // Importing a project: the discovery reads the dossier of the folder first and asks only what
    // the documentation does not answer.
    let dossier = match import_dir {
        Some(dir) => Some(prism_core::import::scan_with(
            dir,
            &prism_core::import::scan_options_for(dir, import_paths, import_scope)?,
        )?),
        None => None,
    };
    let full_prompt = match &dossier {
        Some(dossier) => prism_core::prompts::render(
            workspace_root,
            "plan/import-discovery",
            &prism_core::prompts::Data::new()
                .set("domain_profile", domain_profile.clone())
                .set("model", planning_model.clone())
                .set("request", prompt.trim())
                .set("agent_spec", spec_content.trim())
                .set("import_dossier", dossier.markdown(workspace_root, 3_000, 8)),
        ),
        None => prism_core::prompts::render(
            workspace_root,
            "plan/chat",
            &prism_core::prompts::Data::new()
                .set("context", context_kind.unwrap_or("kanban_feedback"))
                .set("domain_profile", domain_profile.clone())
                .set("model", planning_model.clone())
                .set("request", prompt.trim())
                .rows(
                    "feedback",
                    queued_items
                        .iter()
                        .map(|item| {
                            prism_core::prompts::row([
                                ("ticket", item.ticket_id.clone()),
                                ("source", item.source.clone()),
                                ("message", item.message.clone()),
                            ])
                        })
                        .collect(),
                )
                .set("agent_spec", spec_content.trim())
                .set(
                    "domain_interview",
                    prism_core::domains::interview_extra(workspace_root, &cfg),
                ),
        ),
    };

    let registry = prism_core::CliHarnessRegistry::from_prism_config(&cfg, resolve_prism_binary())
        .with_workspace_root(workspace_root);
    let adapter = registry
        .cli_adapter(&planner.pair.harness)
        .map_err(|e| e.to_string())?;
    let invocation = HarnessInvocation {
        working_dir: workspace_root.to_path_buf(),
        prompt: full_prompt,
        model: Some(planning_model.clone()),
        skill_file: None,
        env: vec![
            ("PRISM_DOMAIN_PROFILE".into(), domain_profile),
            ("PRISM_MODEL".into(), planning_model.clone()),
            ("PRISM_EXECUTION_PHASE".into(), "planning_chat".into()),
            (
                "PRISM_WORKSPACE_ROOT".into(),
                workspace_root.display().to_string(),
            ),
        ],
        resume_session: None,
    };

    let dispatched_ids: Vec<String> = queued_items.iter().map(|i| i.id.clone()).collect();
    let harness_name = adapter.name().to_string();

    match adapter.invoke(&invocation) {
        Ok(out) => {
            let summary = match &out.signal {
                AgentSignal::Advance { summary, .. } => summary.clone(),
                AgentSignal::Regress { reason, .. }
                | AgentSignal::EscalateToPlanning { reason, .. }
                | AgentSignal::Blocked { reason, .. } => reason.clone(),
            };
            Ok(PlanningChatResponse {
                model: planning_model,
                harness: harness_name,
                summary,
                signal: Some(out.signal),
                raw_output: out.stdout,
                dispatched_feedback_ids: dispatched_ids,
                updated_queue: Vec::new(),
            })
        }
        Err(err) => Err(format!(
            "planning chat dispatch on {} ({}) failed: {err}",
            harness_name, planning_model
        )),
    }
}

pub fn probe_workspace_model_endpoint(
    workspace_root: &Path,
    model: &str,
) -> Result<ModelCheckReport, String> {
    if model.trim().is_empty() {
        return Err("model name must not be empty".into());
    }
    let cfg = load_full_prism_config(workspace_root)?;
    let prism_bin = resolve_prism_binary();
    let adapter = CliHarnessAdapter::from_prism_config_cli_only(&cfg, prism_bin)
        .map_err(|e| e.to_string())?;
    let http_client = CurlHttpProbeClient::default();
    Ok(core_check_model_endpoint(
        workspace_root,
        &cfg,
        model,
        &adapter,
        &http_client,
    ))
}

pub fn apply_model_override(
    workspace_root: &Path,
    ticket_id: &str,
    new_model: &str,
    rationale: Option<&str>,
) -> Result<TicketDag, String> {
    if new_model.trim().is_empty() {
        return Err("model name must not be empty".into());
    }

    let cfg = load_full_prism_config(workspace_root)?;
    let models_cfg = cfg.models_config();
    let catalog = resolve_model_catalog_cached_or_configured(workspace_root, &cfg);
    let resolved_model =
        validate_model_selection(&models_cfg, &catalog.effective_models, new_model)
            .map_err(|e| format!("model override rejected: {e}"))?;

    let dag_path = workspace_root.join(".prism").join("tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&dag_path).map_err(|e| e.to_string())?;
    if active_run_pid(workspace_root).is_some() {
        // The active run owns the DAG file: hand the change to it instead of writing here.
        if !dag.tickets.iter().any(|t| t.id == ticket_id) {
            return Err(format!("unknown ticket '{ticket_id}'"));
        }
        core_assign_ticket(workspace_root, ticket_id, Some(&resolved_model))
            .map_err(|e| e.to_string())?;
        return Ok(dag);
    }
    let ticket = dag
        .tickets
        .iter_mut()
        .find(|t| t.id == ticket_id)
        .ok_or_else(|| format!("unknown ticket '{ticket_id}'"))?;

    ticket.model_assignment.model = resolved_model.clone();
    ticket.model_assignment.user_override = true;
    if let Some(reason) = rationale {
        if !reason.trim().is_empty() {
            ticket.model_assignment.rationale = reason.trim().to_string();
        }
    } else {
        ticket.model_assignment.rationale = format!(
            "Manually overridden to {} in PRISM Inspector.",
            resolved_model
        );
    }

    dag.validate().map_err(|e| e.to_string())?;
    dag.save_to_file(&dag_path).map_err(|e| e.to_string())?;
    Ok(dag)
}

pub fn apply_standup_review_config(
    workspace_root: &Path,
    mut standup_review: StandupReviewConfig,
) -> Result<StandupReviewConfig, String> {
    standup_review.tts_engine = standup_review.tts_engine.trim().to_string();
    standup_review.tts_voice = standup_review.tts_voice.trim().to_string();
    standup_review.output_dir = standup_review.output_dir.trim().to_string();

    if standup_review.tts_engine.is_empty() {
        return Err("tts_engine must not be empty".into());
    }
    if standup_review.output_dir.is_empty() {
        return Err("output_dir must not be empty".into());
    }

    let config_path = workspace_root.join("prism.config.toml");
    let mut cfg = PrismConfig::load_from_file(&config_path).map_err(|e| e.to_string())?;
    cfg.standup_review = Some(standup_review.clone());
    cfg.save_to_file(&config_path).map_err(|e| e.to_string())?;
    Ok(standup_review)
}

/// Run blocking work (files, git, processes, network) off the window's thread. A Tauri command
/// declared `fn` runs on the thread that paints the window, so every command that does I/O is
/// `async` and does its work here.
async fn blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| format!("the background task failed: {e}"))?
}

/// What a chosen folder is, so the window can decide what to do with it (see [`inspect_folder`]).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrismFolderSummary {
    pub name: String,
    pub tickets_total: usize,
    pub tickets_done: usize,
    pub milestones: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderInspection {
    pub exists: bool,
    pub writable: bool,
    pub empty: bool,
    pub is_git_repo: bool,
    pub is_prism_project: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prism_summary: Option<PrismFolderSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Set when the project was made by a newer PRISM: it must not be opened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_problem: Option<String>,
}

fn path_is_writable(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| !m.permissions().readonly())
        .unwrap_or(false)
}

/// Look at `root` without changing it: what is there, and whether it is a PRISM project (the
/// same test the importer uses, so the two never disagree).
pub fn inspect_folder_at(root: &Path) -> FolderInspection {
    let mut out = FolderInspection {
        exists: false,
        writable: false,
        empty: false,
        is_git_repo: false,
        is_prism_project: false,
        prism_summary: None,
        problem: None,
        format_problem: None,
    };
    if !root.exists() {
        // A folder that does not exist yet can be created if the nearest folder above it can be written.
        out.writable = root
            .ancestors()
            .skip(1)
            .find(|a| a.is_dir())
            .map(path_is_writable)
            .unwrap_or(false);
        if !out.writable {
            out.problem = Some(format!("{} cannot be created here.", root.display()));
        }
        return out;
    }
    if let Err(e) = prism_core::import::check_importable(root, true) {
        out.exists = true;
        out.problem = Some(e);
        return out;
    }
    out.exists = true;
    out.writable = path_is_writable(root);
    out.empty = std::fs::read_dir(root)
        .map(|mut d| d.next().is_none())
        .unwrap_or(false);
    out.is_git_repo = root.join(".git").exists();
    out.is_prism_project = prism_core::import::is_prism_project(root);
    if out.is_prism_project {
        if let Err(m) = prism_core::check_project_format(root) {
            out.format_problem = Some(m);
            return out;
        }
        let dag_path = [
            root.join(".prism").join("tickets-dag.json"),
            root.join("tickets-dag.json"),
        ]
        .into_iter()
        .find(|p| p.is_file());
        match dag_path.map(|p| TicketDag::load_from_file(&p)) {
            Some(Ok(dag)) => {
                out.prism_summary = Some(PrismFolderSummary {
                    name: dag.project_name.clone(),
                    tickets_total: dag.tickets.len(),
                    tickets_done: dag.tickets.iter().filter(|t| t.status.is_done()).count(),
                    milestones: dag.milestones.len(),
                });
            }
            Some(Err(e)) => {
                out.problem = Some(format!("This PRISM project's plan could not be read: {e}"));
            }
            None => {}
        }
    }
    if !out.writable && out.problem.is_none() {
        out.problem = Some(format!("PRISM cannot write to {}.", root.display()));
    }
    out
}

#[tauri::command]
async fn inspect_folder(path: String) -> Result<FolderInspection, String> {
    blocking(move || Ok(inspect_folder_at(Path::new(path.trim())))).await
}

/// Progress of a running repository clone, emitted as [`CLONE_PROGRESS_EVENT`].
const CLONE_PROGRESS_EVENT: &str = "clone-progress";

/// The cancel flag of the clone in progress, if any (one clone at a time).
static ACTIVE_CLONE: std::sync::Mutex<Option<prism_core::clone::CancelFlag>> =
    std::sync::Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
pub struct CloneResult {
    pub path: String,
}

/// Check a repository address (see `prism_core::clone::validate_repo_url`).
#[tauri::command]
async fn validate_repo_url(
    url: String,
) -> Result<prism_core::clone::RepoUrl, prism_core::clone::CloneError> {
    prism_core::clone::validate_repo_url(&url)
}

/// Copy a repository into `parent_dir/folder_name` (the repository's own name when none is
/// given). Progress arrives as `clone-progress` events; the result is the new folder, which the
/// window then inspects like any chosen folder.
#[tauri::command]
async fn clone_repository(
    app: tauri::AppHandle,
    url: String,
    parent_dir: String,
    folder_name: Option<String>,
    partial: Option<bool>,
) -> Result<CloneResult, prism_core::clone::CloneError> {
    use prism_core::clone::{
        clone_repo_partial_aware, safe_folder_name, validate_repo_url, CancelFlag, CloneError,
        CloneErrorKind,
    };
    let repo = validate_repo_url(&url)?;
    let name = match folder_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        Some(n) if safe_folder_name(n) == n => n.to_string(),
        Some(_) => {
            return Err(CloneError::new(
                CloneErrorKind::Other,
                "The folder name can only use letters, numbers, dashes, dots and underscores.",
            ))
        }
        None => repo.folder_name.clone(),
    };
    let parent = parent_dir.trim().to_string();
    if parent.is_empty() {
        return Err(CloneError::new(
            CloneErrorKind::Other,
            "Choose the folder to put the repository in.",
        ));
    }
    let cancel = CancelFlag::new();
    {
        let mut slot = ACTIVE_CLONE.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(CloneError::new(
                CloneErrorKind::Other,
                "Another copy is already running.",
            ));
        }
        *slot = Some(cancel.clone());
    }
    let url = repo.url.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let dest = Path::new(&parent).join(&name);
        clone_repo_partial_aware(
            &url,
            &dest,
            prism_core::clone::CloneOptions {
                partial: partial.unwrap_or(false),
            },
            &mut |p| {
                let _ = app.emit(CLONE_PROGRESS_EVENT, p);
            },
            &cancel,
        )
    })
    .await;
    *ACTIVE_CLONE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    match result {
        Ok(Ok(path)) => Ok(CloneResult {
            path: path.to_string_lossy().into_owned(),
        }),
        Ok(Err(e)) => Err(e),
        Err(e) => Err(CloneError::new(
            CloneErrorKind::Other,
            format!("the background task failed: {e}"),
        )),
    }
}

/// Stop the clone in progress (no effect when none is running).
#[tauri::command]
async fn cancel_clone() -> Result<(), String> {
    if let Some(flag) = ACTIVE_CLONE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        flag.cancel();
    }
    Ok(())
}

#[tauri::command]
async fn gh_status() -> Result<prism_core::clone::GhStatus, String> {
    blocking(|| Ok(prism_core::clone::gh_status())).await
}

#[tauri::command]
async fn list_github_repos(
    query: Option<String>,
) -> Result<Vec<prism_core::clone::GhRepo>, String> {
    blocking(move || prism_core::clone::list_github_repos(query.as_deref())).await
}

// ---------------------------------------------------------------------------------------------
// Scopes (very large repositories, one part at a time)
// ---------------------------------------------------------------------------------------------

/// Where the scope check reports each step (`scope-check-progress`).
const SCOPE_CHECK_EVENT: &str = "scope-check-progress";

/// The scopes of a project, the ones that could not be read and why queued tickets of a
/// switched-off scope wait.
#[derive(Debug, Clone, Serialize)]
pub struct ScopeList {
    pub scopes: Vec<prism_core::scope_app::ScopeView>,
    pub problems: Vec<String>,
    /// Ticket id to the sentence its card shows.
    pub waiting: HashMap<String, String>,
}

/// How big a repository is, for "Choose a scope".
#[derive(Debug, Clone, Serialize)]
pub struct ScopeNeed {
    pub tracked_files: usize,
    pub required_above: usize,
    pub needs_scope: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScopeSaved {
    pub notes: Vec<String>,
}

/// A step of "Check this scope" as it starts and as it ends.
#[derive(Debug, Clone, Serialize)]
struct ScopeCheckEvent {
    scope: String,
    command: String,
    /// `running`, `passed` or `failed`.
    state: String,
}

/// Runs the scope's checks and tells the window about each one.
struct ReportingRunner {
    app: tauri::AppHandle,
    scope: String,
}

impl prism_core::runner::CommandRunner for ReportingRunner {
    fn run_command(
        &self,
        command: &str,
        working_dir: &Path,
    ) -> prism_core::runner::CommandExecutionLog {
        self.run_command_with_timeout(command, working_dir, None)
    }

    fn run_command_with_timeout(
        &self,
        command: &str,
        working_dir: &Path,
        timeout_secs: Option<u64>,
    ) -> prism_core::runner::CommandExecutionLog {
        let send = |state: &str| {
            let _ = self.app.emit(
                SCOPE_CHECK_EVENT,
                ScopeCheckEvent {
                    scope: self.scope.clone(),
                    command: command.to_string(),
                    state: state.to_string(),
                },
            );
        };
        send("running");
        let log = prism_core::runner::ShellCommandRunner.run_command_with_timeout(
            command,
            working_dir,
            timeout_secs,
        );
        send(if log.success { "passed" } else { "failed" });
        log
    }
}

fn scope_config(root: &Path) -> prism_core::scope::ScopesConfig {
    prism_core::config::PrismConfig::load_from_file(root.join("prism.config.toml"))
        .map(|c| prism_core::scope::config_of(&c))
        .unwrap_or_default()
}

#[tauri::command]
async fn list_scopes(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<ScopeList, String> {
    let root = state.resolve_root(workspace_root)?;
    blocking(move || {
        let (scopes, problems) = prism_core::scope_app::list_views(&root);
        let mut waiting = HashMap::new();
        let off = prism_core::scope::disabled_ids(&root);
        if !off.is_empty() {
            if let Ok(dag) = TicketDag::load_from_file(prism_core::runner::default_dag_path(&root))
            {
                for t in dag.tickets.iter().filter(|t| !t.status.is_done()) {
                    if let Some(reason) = prism_core::scope::waiting_reason(&root, t, &off) {
                        waiting.insert(t.id.clone(), reason);
                    }
                }
            }
        }
        Ok(ScopeList {
            scopes,
            problems,
            waiting,
        })
    })
    .await
}

#[tauri::command]
async fn get_scope(
    state: State<'_, AppState>,
    id: String,
    workspace_root: Option<String>,
) -> Result<prism_core::scope_app::ScopeView, String> {
    let root = state.resolve_root(workspace_root)?;
    blocking(move || prism_core::scope_app::get_view(&root, &id)).await
}

/// The folders and files one level down from `dir` (`""` = the top) in the repository's last
/// commit, with how many files each holds. Reads Git's tree, never the disk.
#[tauri::command]
async fn scope_tree(
    state: State<'_, AppState>,
    dir: String,
    workspace_root: Option<String>,
) -> Result<Vec<prism_core::scope_app::TreeNode>, String> {
    let root = state.resolve_root(workspace_root)?;
    blocking(move || prism_core::scope_app::tree(&root, &dir)).await
}

/// Folders whose names match the words (no model is called).
#[tauri::command]
async fn suggest_scope(
    state: State<'_, AppState>,
    text: String,
    workspace_root: Option<String>,
) -> Result<Vec<prism_core::scope_app::Suggestion>, String> {
    let root = state.resolve_root(workspace_root)?;
    blocking(move || prism_core::scope_app::suggest(&root, &text)).await
}

/// Write a scope file (new or changed). A refused scope comes back as plain words.
#[tauri::command]
async fn save_scope(
    state: State<'_, AppState>,
    scope: prism_core::scope::Scope,
    is_new: bool,
    workspace_root: Option<String>,
) -> Result<ScopeSaved, String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        prism_core::scope_app::save(&root, scope, is_new)
            .map(|notes| ScopeSaved { notes })
            .map_err(|e| prism_core::scope_app::plain_problem(&e))
    })
    .await
}

#[tauri::command]
async fn set_scope_enabled(
    state: State<'_, AppState>,
    id: String,
    on: bool,
    workspace_root: Option<String>,
) -> Result<(), String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        prism_core::scope_cli::set_enabled(&root, &id, on)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn remove_scope(
    state: State<'_, AppState>,
    id: String,
    workspace_root: Option<String>,
) -> Result<(), String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        prism_core::scope_cli::remove(&root, &id)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await
}

/// Try the scope's checks in a temporary folder made the way a ticket folder is. Each step is
/// reported as `scope-check-progress` while it runs.
#[tauri::command]
async fn check_scope(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    workspace_root: Option<String>,
) -> Result<prism_core::scope::CheckReport, String> {
    let root = state.resolve_root(workspace_root)?;
    blocking(move || {
        let runner = ReportingRunner {
            app,
            scope: id.clone(),
        };
        prism_core::scope::check_scope(&root, &scope_config(&root), &id, &runner)
            .map_err(|e| prism_core::scope_app::plain_problem(&e))
    })
    .await
}

/// How many files a repository holds and whether it is too large to plan as a whole.
#[tauri::command]
async fn repo_scope_need(path: String) -> Result<ScopeNeed, String> {
    blocking(move || {
        let root = PathBuf::from(path.trim());
        let cfg = scope_config(&root);
        let tracked = prism_core::import::tracked_file_count(&root);
        Ok(ScopeNeed {
            tracked_files: tracked,
            required_above: cfg.required_above(),
            needs_scope: tracked > cfg.required_above(),
        })
    })
    .await
}

/// A skill or an MCP server that exists on this computer, and where it was found.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExtraItem {
    pub name: String,
    /// `project` (the project's own folder) or `tool` (the AI coding tool's own settings).
    pub source: String,
}

/// The skills and MCP servers the project and the AI coding tool already have. Only names are
/// returned (never a server's command, address or keys).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DetectedExtras {
    pub skills: Vec<ExtraItem>,
    pub mcp_servers: Vec<ExtraItem>,
}

fn skill_names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir() && e.path().join("SKILL.md").is_file())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    names.sort();
    names
}

fn json_keys(file: &Path, key: &str) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let mut keys: Vec<String> = value
        .get(key)
        .and_then(|v| v.as_object())
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    keys.sort();
    keys
}

/// Look in the project folder and in the tool's own folder under `home` (read only).
pub fn detect_extras_in(root: &Path, home: Option<&Path>) -> DetectedExtras {
    let mut out = DetectedExtras::default();
    let add = |list: &mut Vec<ExtraItem>, names: Vec<String>, source: &str| {
        for name in names {
            if !list.iter().any(|i| i.name == name) {
                list.push(ExtraItem {
                    name,
                    source: source.to_string(),
                });
            }
        }
    };
    add(
        &mut out.skills,
        skill_names(&root.join(".claude").join("skills")),
        "project",
    );
    add(
        &mut out.mcp_servers,
        json_keys(&root.join(".mcp.json"), "mcpServers"),
        "project",
    );
    add(
        &mut out.mcp_servers,
        json_keys(&root.join("opencode.json"), "mcp"),
        "project",
    );
    if let Some(home) = home {
        add(
            &mut out.skills,
            skill_names(&home.join(".claude").join("skills")),
            "tool",
        );
        add(
            &mut out.mcp_servers,
            json_keys(&home.join(".claude.json"), "mcpServers"),
            "tool",
        );
    }
    out
}

/// Settings › Advanced: the skills and MCP servers that exist, so the cards show only what there is.
#[tauri::command]
async fn detect_extras(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<DetectedExtras, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        Ok(detect_extras_in(&root, home.as_deref()))
    })
    .await
}

/// Where the folder picker opens: the person's Documents folder, else their home folder.
fn default_folder_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    let docs = home.join("Documents");
    Some(if docs.is_dir() { docs } else { home })
}

#[tauri::command]
async fn default_projects_folder() -> Result<String, String> {
    blocking(move || {
        default_folder_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or_else(|| "no home folder is set".to_string())
    })
    .await
}

#[tauri::command]
async fn load_dag_workspace(
    state: State<'_, AppState>,
    dag_path: Option<String>,
    workspace_root: Option<String>,
) -> Result<WorkspaceSnapshot, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let (mode, queue) = state.runtime_snapshot(&root)?;
        let path_override = dag_path.map(PathBuf::from);
        build_workspace_snapshot(&root, path_override.as_deref(), mode, queue)
    })
    .await
}

/// The effective permissions of a workspace: the mode and, with their sources, the commands
/// agents may run (the project's own, git reads, the stack's toolchain and the user's).
#[tauri::command]
async fn get_effective_permissions(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<prism_core::permissions::EffectivePermissions, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        workspace_effective_permissions(&root)
    })
    .await
}

pub fn workspace_effective_permissions(
    root: &Path,
) -> Result<prism_core::permissions::EffectivePermissions, String> {
    if root.join("prism.config.toml").is_file() {
        return prism_core::permissions::effective_for_workspace(root);
    }
    // No project yet: what a new one would allow before its plan names any command.
    let cfg = default_prism_config();
    Ok(prism_core::permissions::effective(
        &cfg,
        &cfg.permissions_config(),
        None,
        Some(root),
    ))
}

/// Allow one more command (a refused one, from its card): one click. Releases the tickets that
/// wait on it.
#[tauri::command]
async fn allow_agent_command(
    state: State<'_, AppState>,
    command: String,
    workspace_root: Option<String>,
) -> Result<prism_core::permissions::EffectivePermissions, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        prism_core::permissions::allow_and_release(&root, &command)?;
        workspace_effective_permissions(&root)
    })
    .await
}

/// Choose the permission mode (`project_commands`, `approved_list`, `allow_everything`).
#[tauri::command]
async fn set_agent_permission_mode(
    state: State<'_, AppState>,
    mode: String,
    workspace_root: Option<String>,
) -> Result<prism_core::permissions::EffectivePermissions, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let mode = prism_core::permissions::PermissionMode::parse(&mode)
            .ok_or_else(|| format!("unknown permission mode '{mode}'"))?;
        prism_core::permissions::set_mode_and_release(&root, mode)?;
        workspace_effective_permissions(&root)
    })
    .await
}

/// What the wizard's review step shows: how many project commands the agents of the plan would
/// be allowed to run (and the mode), before the project exists.
#[derive(Debug, Clone, Serialize)]
pub struct PermissionPreview {
    pub mode: String,
    pub project_commands: usize,
}

#[tauri::command]
fn preview_agent_permissions(
    dag: TicketDag,
    qa_required_commands: Option<Vec<String>>,
    run_without_asking: bool,
    harness: Option<String>,
    test_strategy: Option<TestStrategy>,
) -> Result<PermissionPreview, String> {
    Ok(preview_permissions(
        &dag,
        qa_required_commands.as_deref().unwrap_or(&[]),
        run_without_asking,
        harness.as_deref().unwrap_or("claude"),
        test_strategy.unwrap_or_default(),
    ))
}

pub fn preview_permissions(
    dag: &TicketDag,
    gate_commands: &[String],
    run_without_asking: bool,
    harness: &str,
    test_strategy: TestStrategy,
) -> PermissionPreview {
    let mut cfg = default_prism_config();
    apply_project_setup(
        &mut cfg,
        &ProjectSetup {
            harness: harness.to_string(),
            planning_model: "planning".into(),
            execution_model: "fast".into(),
            e2e_vision_model: None,
            advisor_model: None,
            test_strategy,
            run_without_asking,
        },
        gate_commands,
    );
    let eff = prism_core::permissions::effective(&cfg, &cfg.permissions_config(), Some(dag), None);
    PermissionPreview {
        mode: eff.mode.as_str().to_string(),
        project_commands: eff.entries.len(),
    }
}

#[tauri::command]
async fn list_workspaces(state: State<'_, AppState>) -> Result<Vec<WorkspaceSummary>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let active = state
            .active_workspace_root
            .lock()
            .map_err(|_| "failed to lock active_workspace_root".to_string())?
            .clone();
        let known = state
            .known_workspaces
            .lock()
            .map_err(|_| "failed to lock known_workspaces".to_string())?
            .clone();
        let mut out = Vec::new();
        for root in known {
            if let Ok(summary) = summarize_workspace(&root, root == active) {
                out.push(summary);
            }
        }
        Ok(out)
    })
    .await
}

/// Opens `root` as the active project (the work of [`open_workspace`]).
fn open_workspace_at(state: &AppState, root: PathBuf) -> Result<WorkspaceSnapshot, String> {
    // A project made by a newer PRISM is refused before anything is written to it.
    prism_core::check_project_format(&root)?;
    // Opening a PRISM workspace is one of the moments missing prompt and agent files are
    // written from their factory defaults (existing files are never touched).
    if root.join("prism.config.toml").is_file() {
        prism_core::prompts::ensure_files(&root);
    }
    let (mode, queue) = state.runtime_snapshot(&root)?;
    let snapshot = build_workspace_snapshot(&root, None, mode, queue)?;
    {
        let mut known = state
            .known_workspaces
            .lock()
            .map_err(|_| "failed to lock known_workspaces".to_string())?;
        if !known.contains(&root) {
            known.push(root.clone());
        }
    }
    {
        let mut active = state
            .active_workspace_root
            .lock()
            .map_err(|_| "failed to lock active_workspace_root".to_string())?;
        *active = root;
    }
    Ok(snapshot)
}

#[tauri::command]
async fn open_workspace(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_root: String,
) -> Result<WorkspaceSnapshot, String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = PathBuf::from(workspace_root.trim());
        let snapshot = open_workspace_at(&state, root.clone())?;
        remember_project(&app, &root);
        Ok(snapshot)
    })
    .await
}

#[tauri::command]
async fn create_project_workspace(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    request: CreateProjectRequest,
) -> Result<WorkspaceSnapshot, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let template_root = state.active_workspace_root.lock().ok().map(|g| g.clone());
        let snapshot =
            initialize_project_workspace_with_template(&request, template_root.as_deref())?;
        let root = PathBuf::from(&snapshot.workspace_root);
        {
            let mut known = state
                .known_workspaces
                .lock()
                .map_err(|_| "failed to lock known_workspaces".to_string())?;
            if !known.contains(&root) {
                known.push(root.clone());
            }
        }
        {
            let mut active = state
                .active_workspace_root
                .lock()
                .map_err(|_| "failed to lock active_workspace_root".to_string())?;
            *active = root.clone();
        }
        remember_project(&app, &root);
        Ok(snapshot)
    })
    .await
}

#[tauri::command]
async fn load_full_config(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<PrismConfig, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        load_full_prism_config(&root)
    })
    .await
}

#[tauri::command]
async fn save_full_config(
    state: State<'_, AppState>,
    config: PrismConfig,
    workspace_root: Option<String>,
) -> Result<WorkspaceSnapshot, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        save_full_prism_config(&root, &config)?;
        let (mode, queue) = state.runtime_snapshot(&root)?;
        build_workspace_snapshot(&root, None, mode, queue)
    })
    .await
}

#[tauri::command]
async fn list_agent_specs(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<Vec<AgentSpecFile>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        read_agent_spec_files(&root)
    })
    .await
}

#[tauri::command]
async fn save_agent_spec(
    state: State<'_, AppState>,
    relative_path: String,
    content: String,
    workspace_root: Option<String>,
) -> Result<AgentSpecFile, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        write_agent_spec_file(&root, &relative_path, &content)
    })
    .await
}

#[tauri::command]
async fn list_workspace_files(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<Vec<WorkspaceFileEntry>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        collect_workspace_files(&root)
    })
    .await
}

#[tauri::command]
async fn read_workspace_file(
    state: State<'_, AppState>,
    relative_path: String,
    workspace_root: Option<String>,
) -> Result<WorkspaceFileContent, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        read_workspace_file_safe(&root, &relative_path)
    })
    .await
}

#[tauri::command]
async fn read_workspace_image(
    state: State<'_, AppState>,
    relative_path: String,
    workspace_root: Option<String>,
) -> Result<String, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        read_workspace_image_safe(&root, &relative_path)
    })
    .await
}

#[tauri::command]
async fn write_workspace_file(
    state: State<'_, AppState>,
    relative_path: String,
    content: String,
    workspace_root: Option<String>,
) -> Result<WorkspaceFileContent, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        write_workspace_file_safe(&root, &relative_path, &content)
    })
    .await
}

#[tauri::command]
async fn generate_standup_review(
    state: State<'_, AppState>,
    milestone_id: String,
    manifest_path: Option<String>,
    workspace_root: Option<String>,
) -> Result<StandupReviewReportDto, String> {
    let root = state.resolve_root(workspace_root)?;
    let mid = milestone_id.clone();
    let mpath = manifest_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        generate_workspace_standup_review(&root, &mid, mpath.as_deref())
    })
    .await
    .map_err(|e| format!("standup review task failed: {e}"))?
}

#[tauri::command]
async fn get_git_status_and_diff(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<GitDiffReport, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        collect_git_diff_report(&root)
    })
    .await
}

#[tauri::command]
async fn override_ticket_model(
    state: State<'_, AppState>,
    ticket_id: String,
    model: String,
    rationale: Option<String>,
    workspace_root: Option<String>,
) -> Result<WorkspaceSnapshot, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        apply_model_override(&root, &ticket_id, &model, rationale.as_deref())?;
        let (mode, queue) = state.runtime_snapshot(&root)?;
        build_workspace_snapshot(&root, None, mode, queue)
    })
    .await
}

#[tauri::command]
fn queue_ticket_feedback(
    state: State<'_, AppState>,
    ticket_id: String,
    message: String,
    source: Option<String>,
    workspace_root: Option<String>,
) -> Result<Vec<QueuedFeedbackItem>, String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err("feedback message must not be empty".into());
    }
    let root = state.resolve_root(workspace_root)?;
    let mut map = state
        .runtime_by_workspace
        .lock()
        .map_err(|_| "failed to lock runtime_by_workspace".to_string())?;
    let runtime = map.entry(root).or_default();
    let next_id = format!("fb-{}", runtime.feedback_queue.len() + 1);
    runtime.feedback_queue.push(QueuedFeedbackItem {
        id: next_id,
        ticket_id,
        message: trimmed.to_string(),
        source: source.unwrap_or_else(|| "planning_chat".into()),
        status: "queued".into(),
    });
    Ok(runtime.feedback_queue.clone())
}

#[tauri::command]
async fn update_standup_review_config(
    state: State<'_, AppState>,
    standup_review: StandupReviewConfig,
    workspace_root: Option<String>,
) -> Result<WorkspaceSnapshot, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        apply_standup_review_config(&root, standup_review)?;
        let (mode, queue) = state.runtime_snapshot(&root)?;
        build_workspace_snapshot(&root, None, mode, queue)
    })
    .await
}

#[tauri::command]
fn set_launch_mode(
    state: State<'_, AppState>,
    mode: LaunchMode,
    workspace_root: Option<String>,
) -> Result<LaunchMode, String> {
    let root = state.resolve_root(workspace_root)?;
    let mut map = state
        .runtime_by_workspace
        .lock()
        .map_err(|_| "failed to lock runtime_by_workspace".to_string())?;
    let runtime = map.entry(root).or_default();
    runtime.launch_mode = mode;
    Ok(runtime.launch_mode)
}

#[tauri::command]
async fn list_available_models(
    state: State<'_, AppState>,
    refresh: bool,
    harness_override: Option<String>,
    workspace_root: Option<String>,
    cache_only: Option<bool>,
) -> Result<ModelCatalog, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        if cache_only.unwrap_or(false) {
            return cached_workspace_models(&root, harness_override.as_deref());
        }
        list_workspace_models_for_harness(&root, refresh, harness_override.as_deref())
    })
    .await
}

#[tauri::command]
async fn check_model_endpoint(
    state: State<'_, AppState>,
    model: String,
    workspace_root: Option<String>,
) -> Result<ModelCheckReport, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        probe_workspace_model_endpoint(&root, &model)
    })
    .await
}

#[tauri::command]
async fn launch_workspace_app(
    state: State<'_, AppState>,
    mode: LaunchMode,
    workspace_root: Option<String>,
) -> Result<LaunchResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        {
            let mut map = state
                .runtime_by_workspace
                .lock()
                .map_err(|_| "failed to lock runtime_by_workspace".to_string())?;
            map.entry(root.clone()).or_default().launch_mode = mode;
        }
        core_launch_workspace_app(&root, mode).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn get_run_state(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<RunState, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        load_or_init_workspace_run_state(&root)
    })
    .await
}

/// Result of asking for a run to start.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartRunResult {
    /// True when this call started a run; false when one was already active.
    pub started: bool,
    pub already_running: bool,
    /// PID of the process running the orchestrator, when one was already active.
    pub active_pid: Option<u32>,
    pub message: String,
    /// The run state as last persisted. On `started` its status is shown as `running`; the
    /// runner writes the real state from then on.
    pub state: RunState,
}

/// Result of a request that an active run applies asynchronously (through its inbox).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlResult {
    /// True when the change is already in the files; false when it was only requested and the
    /// active run will apply it at its next scheduling step.
    pub applied: bool,
    pub run_active: bool,
    pub message: String,
    pub state: RunState,
}

/// Stop every agent this process started: nothing may outlive the app.
pub fn shutdown_agents() -> usize {
    request_shutdown();
    terminate_all_children()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Record why a background run stopped. Never touches the files while another run owns them.
pub fn record_run_failure(workspace_root: &Path, err: &RunnerError) {
    if matches!(err, RunnerError::AlreadyRunning { .. }) || active_run_pid(workspace_root).is_some()
    {
        // Another process is the single writer of the run state; it reports its own progress.
        return;
    }
    let mut state = match load_or_init_workspace_run_state(workspace_root) {
        Ok(state) => state,
        Err(_) => return,
    };
    // The run is over: `running` would be a lie. `blocked` tells the user it needs attention.
    if matches!(state.status, RunStatus::Running | RunStatus::Idle) {
        state.status = RunStatus::Blocked;
    }
    state.pause_requested = false;
    state.updated_at_epoch_secs = now_secs();
    let event = RunEvent {
        config: None,
        timestamp_epoch_secs: state.updated_at_epoch_secs,
        ticket_id: None,
        milestone_id: None,
        event_type: "error".into(),
        state: None,
        model: None,
        command: None,
        exit_code: None,
        tokens: None,
        usage: None,
        session: None,
        estimated: false,
        agent: None,
        message: format!("The run stopped with an error: {err}"),
    };
    let _ = record_event(workspace_root, &mut state, event);
    let _ = save_run_state(workspace_root, &state);
}

fn starting_runs() -> &'static Mutex<std::collections::HashSet<PathBuf>> {
    static STARTING: std::sync::OnceLock<Mutex<std::collections::HashSet<PathBuf>>> =
        std::sync::OnceLock::new();
    STARTING.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

/// Owns the "starting" mark of one workspace. Only a successful claim makes a guard, and it
/// clears the mark when dropped (when the runner thread ends, or when starting fails early), so
/// nobody clears a mark that another start owns.
struct StartingGuard(PathBuf);

impl StartingGuard {
    /// Mark `root` as starting. `None` when another start already holds the mark: mark and check
    /// are one step, so two concurrent starts cannot both go on.
    fn claim(root: &Path) -> Option<Self> {
        let mut set = starting_runs().lock().ok()?;
        set.insert(root.to_path_buf())
            .then(|| Self(root.to_path_buf()))
    }
}

impl Drop for StartingGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = starting_runs().lock() {
            set.remove(&self.0);
        }
    }
}

/// True from the moment a run was asked for until the runner holds the run lock (its thread is
/// syncing files, checking prerequisites, preparing), and false once the run is active or ended.
pub fn run_is_starting(root: &Path) -> bool {
    let marked = starting_runs()
        .lock()
        .map(|set| set.contains(root))
        .unwrap_or(false);
    marked && active_run_pid(root).is_none()
}

/// Start the orchestrator for `root` on a background thread.
///
/// Returns "already running" without touching any file when a run is active. Everything that can
/// fail before the run exists (configuration, harness) fails this call, so the user sees why;
/// a failure of the run itself is recorded as an `error` event with a truthful status.
pub fn start_workspace_run(
    root: &Path,
    max_parallel: usize,
    pause_flag: Arc<AtomicBool>,
) -> Result<StartRunResult, String> {
    // Claim and check in one step: a second start while one is starting, or a run is active,
    // starts nothing. The guard also clears the claim if anything below fails before the thread.
    let already = |pid: Option<u32>, message: String| -> Result<StartRunResult, String> {
        Ok(StartRunResult {
            started: false,
            already_running: true,
            active_pid: pid,
            message,
            state: load_or_init_workspace_run_state(root)?,
        })
    };
    let Some(starting) = StartingGuard::claim(root) else {
        let pid = active_run_pid(root);
        return already(
            pid,
            match pid {
                Some(pid) => {
                    format!("A build is already running for this project (process {pid}).")
                }
                None => "A run is already starting for this workspace.".into(),
            },
        );
    };
    if let Some(pid) = active_run_pid(root) {
        return already(
            Some(pid),
            format!("A build is already running for this project (process {pid})."),
        );
    }
    let cfg = load_full_prism_config(root)
        .map_err(|e| format!("The run could not start: prism.config.toml is not usable: {e}"))?;
    // Fail early on a misconfigured active harness; roles may name other harnesses, which the
    // registry builds on demand.
    CliHarnessAdapter::from_prism_config(&cfg, resolve_prism_binary())
        .map_err(|e| format!("The run could not start: {e}"))?;
    let registry = prism_core::CliHarnessRegistry::from_prism_config(&cfg, resolve_prism_binary())
        .with_workspace_root(root);
    let mut state = load_or_init_workspace_run_state(root)?;

    // A shutdown requested for an earlier run (or a closed window) must not stop this one.
    clear_shutdown_request();
    pause_flag.store(false, Ordering::SeqCst);

    let bg_root = root.to_path_buf();
    let max_p = max_parallel.max(1);
    // "Starting" until the runner holds the run lock (see `run_is_starting`); the thread owns
    // the claim from here on.
    std::thread::spawn(move || {
        let _starting = starting;
        let opts = RunnerOptions {
            dag_path: None,
            config_path: Some(bg_root.join("prism.config.toml")),
            max_parallel: max_p,
            pause_flag: Some(pause_flag),
            max_run_usd: None,
        };
        if let Err(err) = prism_core::run_orchestrator_with_registry(
            &bg_root,
            &opts,
            &registry,
            &ShellCommandRunner,
        ) {
            record_run_failure(&bg_root, &err);
        }
        // A "Stop now" (or a closing window) raised the shutdown flag to end this run; the next
        // run, and everything else the app starts, must not inherit it.
        clear_shutdown_request();
    });

    // Shown, not written: the runner persists the real state as soon as it holds the run lock.
    state.status = RunStatus::Running;
    state.pause_requested = false;
    state.max_parallel = max_p;
    Ok(StartRunResult {
        started: true,
        already_running: false,
        active_pid: None,
        // The runner checks the plan's prerequisites itself, off this call, and reports what is
        // missing as an event and a request for the person; nothing is run here.
        message: "Run started.".into(),
        state,
    })
}

#[tauri::command]
async fn start_execution_run(
    state: State<'_, AppState>,
    max_parallel: Option<usize>,
    workspace_root: Option<String>,
) -> Result<StartRunResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let pause_flag = {
            let mut flags = state
                .pause_flags
                .lock()
                .map_err(|_| "failed to lock pause_flags".to_string())?;
            flags
                .entry(root.clone())
                .or_insert_with(|| Arc::new(AtomicBool::new(false)))
                .clone()
        };
        start_workspace_run(&root, max_parallel.unwrap_or(2), pause_flag)
    })
    .await
}

/// Ask for a pause. With an active run this is a request: the run pauses itself once the agent
/// steps in flight finish.
pub fn pause_workspace_run(root: &Path) -> Result<ControlResult, String> {
    let run_active = active_run_pid(root).is_some();
    let state = request_pause_run(root).map_err(|e| e.to_string())?;
    Ok(ControlResult {
        applied: !run_active,
        run_active,
        message: if run_active {
            "Pause requested. The run stops after the agent steps in progress finish.".into()
        } else {
            "Paused.".into()
        },
        state,
    })
}

/// Result of stopping the active run at once.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StopRunResult {
    /// True when a run was active and was told to stop.
    pub stopped: bool,
    /// Agent steps that were in flight; they are requeued and redone on the next run.
    pub interrupted: Vec<prism_core::runner::ActiveStep>,
    pub message: String,
    pub state: RunState,
}

/// Stop the active run now (an app run through its shutdown flag, a CLI run with SIGTERM). Agents
/// are killed, the steps in flight are requeued and resumed by the next run.
pub fn stop_workspace_run(root: &Path) -> Result<StopRunResult, String> {
    if active_run_pid(root).is_none() {
        return Ok(StopRunResult {
            stopped: false,
            interrupted: Vec::new(),
            message: "No run is active.".into(),
            state: load_or_init_workspace_run_state(root)?,
        });
    }
    let report = prism_core::run_control::stop_active_run(root, std::time::Duration::from_secs(20))
        .map_err(|e| e.to_string())?;
    let message = if report.interrupted.is_empty() {
        "The run was stopped. No agent step was in flight.".to_string()
    } else {
        let steps: Vec<String> = report
            .interrupted
            .iter()
            .map(|s| format!("{} ({})", s.ticket_id, s.state_id))
            .collect();
        format!(
            "The run was stopped. Interrupted: {}. Each is redone when you resume.",
            steps.join(", ")
        )
    };
    Ok(StopRunResult {
        stopped: true,
        interrupted: report.interrupted,
        message,
        state: load_or_init_workspace_run_state(root)?,
    })
}

#[tauri::command]
async fn stop_execution_run(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<StopRunResult, String> {
    let root = state.resolve_root(workspace_root)?;
    tauri::async_runtime::spawn_blocking(move || stop_workspace_run(&root))
        .await
        .map_err(|e| format!("stopping the run failed: {e}"))?
}

/// What the run is doing (phase, process, agents working, what waits), for any run in this
/// workspace: one started from the app or from the `prism` command.
#[tauri::command]
async fn get_run_control_status(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<prism_core::run_control::RunControlStatus, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        prism_core::run_control::run_control_status(&root).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn pause_execution_run(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<ControlResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        if let Ok(flags) = state.pause_flags.lock() {
            if let Some(flag) = flags.get(&root) {
                flag.store(true, Ordering::SeqCst);
            }
        }
        pause_workspace_run(&root)
    })
    .await
}

/// Resolve a ticket's escalation. With an active run this is a request applied by the runner.
pub fn resolve_workspace_escalation(
    root: &Path,
    ticket_id: &str,
    resolution_note: &str,
    resume_state: Option<&str>,
) -> Result<ControlResult, String> {
    let run_active = active_run_pid(root).is_some();
    let state = resolve_ticket_escalation(root, ticket_id, resolution_note, resume_state, None)
        .map_err(|e| e.to_string())?;
    Ok(ControlResult {
        applied: !run_active,
        run_active,
        message: if run_active {
            format!("Resolution for {ticket_id} sent to the active run; it is applied at its next step.")
        } else {
            format!("{ticket_id} is unblocked and queued again.")
        },
        state,
    })
}

#[tauri::command]
async fn resolve_escalation(
    state: State<'_, AppState>,
    ticket_id: String,
    resolution_note: String,
    resume_state: Option<String>,
    workspace_root: Option<String>,
) -> Result<ControlResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        resolve_workspace_escalation(&root, &ticket_id, &resolution_note, resume_state.as_deref())
    })
    .await
}

/// Resolve a milestone that waits for a human; its end-to-end check is dispatched again.
pub fn resolve_workspace_milestone(
    root: &Path,
    milestone_id: &str,
    resolution_note: &str,
) -> Result<ControlResult, String> {
    let run_active = active_run_pid(root).is_some();
    resolve_milestone_block(root, milestone_id, resolution_note).map_err(|e| e.to_string())?;
    Ok(ControlResult {
        applied: !run_active,
        run_active,
        message: if run_active {
            format!("Resolution for milestone {milestone_id} sent to the active run.")
        } else {
            format!("Milestone {milestone_id} is released; its check runs again on the next run.")
        },
        state: load_or_init_workspace_run_state(root)?,
    })
}

#[tauri::command]
async fn resolve_milestone(
    state: State<'_, AppState>,
    milestone_id: String,
    resolution_note: String,
    workspace_root: Option<String>,
) -> Result<ControlResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        resolve_workspace_milestone(&root, &milestone_id, &resolution_note)
    })
    .await
}

/// Assign a ticket to a person (`model` = None) or to a model.
pub fn assign_workspace_ticket(
    root: &Path,
    ticket_id: &str,
    model: Option<&str>,
) -> Result<ControlResult, String> {
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let applied = core_assign_ticket(root, ticket_id, model).map_err(|e| e.to_string())?;
    let who = model
        .map(|m| m.to_string())
        .unwrap_or_else(|| "you".to_string());
    Ok(ControlResult {
        applied,
        run_active: !applied,
        message: if applied {
            format!("{ticket_id} is assigned to {who}.")
        } else {
            format!("Asked the active run to assign {ticket_id} to {who}; a refusal shows up on the ticket's thread.")
        },
        state: load_or_init_workspace_run_state(root)?,
    })
}

#[tauri::command]
async fn assign_ticket(
    state: State<'_, AppState>,
    ticket_id: String,
    model: Option<String>,
    workspace_root: Option<String>,
) -> Result<ControlResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        assign_workspace_ticket(&root, &ticket_id, model.as_deref())
    })
    .await
}

/// A person approves or rejects a ticket parked at a human gate. A rejection needs a note; the
/// ticket moves on (or back, per the gate's `on_fail`) when it is next scheduled.
pub fn decide_workspace_ticket_gate(
    root: &Path,
    ticket_id: &str,
    approved: bool,
    note: &str,
) -> Result<ControlResult, String> {
    if !approved && note.trim().is_empty() {
        return Err("Say what should change before rejecting.".into());
    }
    let applied = prism_core::decide_ticket_gate(root, ticket_id, approved, note)
        .map_err(|e| e.to_string())?;
    let verdict = if approved { "approved" } else { "rejected" };
    Ok(ControlResult {
        applied,
        run_active: !applied,
        message: if applied {
            format!("{ticket_id} is {verdict}. Start the run to continue.")
        } else {
            format!("Your decision on {ticket_id} ({verdict}) was sent to the active run.")
        },
        state: load_or_init_workspace_run_state(root)?,
    })
}

#[tauri::command]
async fn decide_ticket_gate(
    state: State<'_, AppState>,
    ticket_id: String,
    approved: bool,
    note: Option<String>,
    workspace_root: Option<String>,
) -> Result<ControlResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        decide_workspace_ticket_gate(&root, &ticket_id, approved, note.as_deref().unwrap_or(""))
    })
    .await
}

/// A person hands in their work on a human-assigned ticket; QA, gates and merge follow.
pub fn submit_workspace_ticket(
    root: &Path,
    ticket_id: &str,
    summary: &str,
) -> Result<ControlResult, String> {
    if summary.trim().is_empty() {
        return Err("Say in a sentence what you changed before submitting.".into());
    }
    let applied = core_submit_ticket(root, ticket_id, summary).map_err(|e| e.to_string())?;
    Ok(ControlResult {
        applied,
        run_active: !applied,
        message: if applied {
            format!("{ticket_id} is submitted and queued for QA. Start the run to continue.")
        } else {
            format!("Submission of {ticket_id} sent to the active run; QA follows.")
        },
        state: load_or_init_workspace_run_state(root)?,
    })
}

#[tauri::command]
async fn submit_ticket(
    state: State<'_, AppState>,
    ticket_id: String,
    summary: String,
    workspace_root: Option<String>,
) -> Result<ControlResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        submit_workspace_ticket(&root, &ticket_id, &summary)
    })
    .await
}

/// Post a comment as the human to a ticket, a milestone (`milestone:<id>`) or `general`.
pub fn post_workspace_board_comment(
    root: &Path,
    subject: &str,
    body: &str,
) -> Result<ControlResult, String> {
    let subject = subject.trim();
    let body = body.trim();
    if body.is_empty() {
        return Err("The comment is empty.".into());
    }
    let subject = if subject.is_empty() {
        prism_core::board::GENERAL_SUBJECT
    } else {
        subject
    };
    let applied = core_post_board_comment(root, subject, body, "human", None, None)
        .map_err(|e| e.to_string())?;
    Ok(ControlResult {
        applied,
        run_active: !applied,
        message: if applied {
            "Comment posted.".into()
        } else {
            "Comment sent to the active run; it appears on the board in a moment.".into()
        },
        state: load_or_init_workspace_run_state(root)?,
    })
}

#[tauri::command]
async fn post_board_comment(
    state: State<'_, AppState>,
    subject: String,
    body: String,
    workspace_root: Option<String>,
) -> Result<ControlResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        post_workspace_board_comment(&root, &subject, &body)
    })
    .await
}

/// Override a decision PRISM took itself (`prism decision override`).
pub fn override_workspace_decision(
    root: &Path,
    decision_id: &str,
    choice: &str,
) -> Result<ControlResult, String> {
    let (applied, message) =
        prism_core::override_decision(root, decision_id, choice).map_err(|e| e.to_string())?;
    Ok(ControlResult {
        applied,
        run_active: !applied,
        message: if applied {
            message.replace("\\n", " ")
        } else {
            "Override sent to the active run; it applies in a moment.".into()
        },
        state: load_or_init_workspace_run_state(root)?,
    })
}

#[tauri::command]
async fn override_decision(
    state: State<'_, AppState>,
    decision_id: String,
    choice: String,
    workspace_root: Option<String>,
) -> Result<ControlResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        override_workspace_decision(&root, &decision_id, &choice)
    })
    .await
}

/// A board entry with the token usage of the dispatch it reports, when one can be matched.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardEntryView {
    #[serde(flatten)]
    pub entry: BoardEntry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
}

/// Token usage of one ticket so far.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TicketUsage {
    pub usage: TokenUsage,
    pub fresh_dispatches: u64,
    pub resumed_dispatches: u64,
}

/// Everything the Board, the Inspector and the usage panel show that is not in the DAG.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkspaceActivity {
    /// PID of the process running the orchestrator, if a run is active.
    pub active_run_pid: Option<u32>,
    /// A run was asked for and its runner has not taken the run lock yet (it is preparing).
    #[serde(default)]
    pub starting: bool,
    /// Every board entry, oldest first.
    pub board: Vec<BoardEntryView>,
    pub usage_by_model: HashMap<String, TokenUsage>,
    pub usage_by_role: HashMap<String, TokenUsage>,
    /// Usage per harness that actually ran the dispatches.
    #[serde(default)]
    pub usage_by_harness: HashMap<String, TokenUsage>,
    /// Usage of the dispatches that ran on a fallback pair.
    #[serde(default)]
    pub usage_on_fallback: TokenUsage,
    /// Usage of dispatches that started a new agent session.
    pub fresh: TokenUsage,
    /// Usage of dispatches that resumed an earlier agent session.
    pub resumed: TokenUsage,
    /// Usage per ticket ID (and `milestone:<id>`).
    pub by_ticket: HashMap<String, TicketUsage>,
    /// Requests waiting in the inbox for the active run.
    pub pending_requests: usize,
}

/// What the activity view takes from one `usage` event.
#[derive(Clone)]
struct UsageRow {
    subject: String,
    state: String,
    timestamp: u64,
    usage: TokenUsage,
    resumed: bool,
}

/// The usage events read so far from one workspace's `events.jsonl`, and where reading stopped.
#[derive(Default)]
struct EventTail {
    /// Bytes consumed: the end of the last complete line read.
    offset: u64,
    /// The first bytes of the file when it was read, to notice a replaced (rotated) file.
    head: Vec<u8>,
    rows: Vec<UsageRow>,
}

const EVENT_HEAD_BYTES: usize = 64;

fn event_tails() -> &'static Mutex<HashMap<PathBuf, EventTail>> {
    static TAILS: std::sync::OnceLock<Mutex<HashMap<PathBuf, EventTail>>> =
        std::sync::OnceLock::new();
    TAILS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn usage_row(event: RunEvent) -> Option<UsageRow> {
    if event.event_type != "usage" {
        return None;
    }
    let usage = event.usage?;
    let subject = match (&event.ticket_id, &event.milestone_id) {
        (Some(ticket), _) => ticket.clone(),
        (None, Some(milestone)) => prism_core::milestone_subject(milestone),
        (None, None) => prism_core::board::GENERAL_SUBJECT.to_string(),
    };
    Some(UsageRow {
        subject,
        state: event.state.unwrap_or_default(),
        timestamp: event.timestamp_epoch_secs,
        resumed: event.session.as_ref().is_some_and(|s| s.resumed),
        usage,
    })
}

/// Read what `events.jsonl` gained since the last call and fold it into `tail`. A file that got
/// shorter, or whose first bytes changed, was truncated or replaced: it is read again from the
/// start. A last line without its newline yet (the runner is mid-write) waits for the next call.
fn advance_event_tail(path: &Path, tail: &mut EventTail) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        *tail = EventTail::default();
        return;
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut head = vec![0u8; EVENT_HEAD_BYTES.min(len as usize)];
    if file.read_exact(&mut head).is_err() {
        *tail = EventTail::default();
        return;
    }
    let replaced = len < tail.offset
        || head.len() < tail.head.len()
        || head[..tail.head.len()] != tail.head[..];
    if replaced {
        *tail = EventTail::default();
    }
    tail.head = head;
    if len == tail.offset || file.seek(SeekFrom::Start(tail.offset)).is_err() {
        return;
    }
    let mut fresh = Vec::new();
    if file
        .take(len - tail.offset)
        .read_to_end(&mut fresh)
        .is_err()
    {
        return;
    }
    let Some(complete) = fresh.iter().rposition(|b| *b == b'\n').map(|i| i + 1) else {
        return;
    };
    tail.offset += complete as u64;
    for line in String::from_utf8_lossy(&fresh[..complete]).lines() {
        if let Some(row) = serde_json::from_str::<RunEvent>(line)
            .ok()
            .and_then(usage_row)
        {
            tail.rows.push(row);
        }
    }
}

/// The usage events of a workspace, oldest first. Only the part of the log written since the
/// last call is read; the polling window asks every few seconds during a long run.
fn read_usage_events(workspace_root: &Path) -> Vec<UsageRow> {
    let path = events_log_path(workspace_root);
    let Ok(mut tails) = event_tails().lock() else {
        return Vec::new();
    };
    let tail = tails.entry(workspace_root.to_path_buf()).or_default();
    advance_event_tail(&path, tail);
    tail.rows.clone()
}

/// Collect the board, usage totals and per-ticket usage of a workspace (read-only).
pub fn collect_workspace_activity(workspace_root: &Path) -> WorkspaceActivity {
    let rows = read_usage_events(workspace_root);
    let mut activity = WorkspaceActivity {
        active_run_pid: active_run_pid(workspace_root),
        starting: run_is_starting(workspace_root),
        ..WorkspaceActivity::default()
    };
    if let Ok(Some(state)) = load_run_state(workspace_root) {
        activity.usage_by_model = state.usage_by_model;
        activity.usage_by_role = state.usage_by_role;
        activity.usage_by_harness = state.usage_by_harness;
        activity.usage_on_fallback = state.usage_on_fallback;
    }
    activity.pending_requests =
        std::fs::read_to_string(workspace_root.join(prism_core::INBOX_REL_PATH))
            .map(|raw| raw.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0);

    // (subject, state) -> usage events, oldest first; each is handed to at most one board entry.
    let mut usage_events: Vec<(String, String, u64, TokenUsage, bool)> = Vec::new();
    for row in rows {
        if row.resumed {
            activity.resumed.accumulate(&row.usage);
        } else {
            activity.fresh.accumulate(&row.usage);
        }
        let per_ticket = activity.by_ticket.entry(row.subject.clone()).or_default();
        per_ticket.usage.accumulate(&row.usage);
        if row.resumed {
            per_ticket.resumed_dispatches += 1;
        } else {
            per_ticket.fresh_dispatches += 1;
        }
        usage_events.push((row.subject, row.state, row.timestamp, row.usage, false));
    }

    let board = read_board(workspace_root).unwrap_or_default();
    activity.board = board
        .into_iter()
        .map(|entry| {
            // One dispatch produces one `attempt` (or, for the QA verdict, one `review`) entry.
            let reports_dispatch = matches!(
                entry.kind,
                prism_core::BoardKind::Attempt | prism_core::BoardKind::Review
            );
            let usage = if reports_dispatch {
                let state_id = entry.state_id.clone().unwrap_or_default();
                usage_events
                    .iter_mut()
                    .filter(|(subject, state, ts, _, taken)| {
                        !*taken
                            && *subject == entry.subject
                            && (state_id.is_empty() || *state == state_id)
                            && ts.abs_diff(entry.timestamp_epoch_secs) <= 5
                    })
                    .min_by_key(|(_, _, ts, _, _)| ts.abs_diff(entry.timestamp_epoch_secs))
                    .map(|found| {
                        found.4 = true;
                        found.3.clone()
                    })
            } else {
                None
            };
            BoardEntryView { entry, usage }
        })
        .collect();
    activity
}

#[tauri::command]
async fn get_workspace_activity(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<WorkspaceActivity, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        Ok(collect_workspace_activity(&root))
    })
    .await
}

/// Generate a project plan with the planning model (see `prism_core::plan_gen`). The planner runs
/// in an empty scratch directory so it neither reads nor changes the workspace that is open.
pub fn generate_workspace_project_plan(
    workspace_root: &Path,
    req: &GenerateProjectPlanRequest,
    progress: &(dyn Fn(PlanProgress) + Sync),
) -> Result<GeneratedProjectPlan, String> {
    generate_workspace_project_plan_with(
        workspace_root,
        req,
        false,
        progress,
        &prism_core::clone::CancelFlag::new(),
    )
}

/// [`generate_workspace_project_plan`]; `resume` continues from the stage results an earlier
/// attempt for the same request left in the workspace. Prompts are read from the open
/// workspace's own files, and a usage limit waits or falls back as in a run.
pub fn generate_workspace_project_plan_with(
    workspace_root: &Path,
    req: &GenerateProjectPlanRequest,
    resume: bool,
    progress: &(dyn Fn(PlanProgress) + Sync),
    cancel: &prism_core::clone::CancelFlag,
) -> Result<GeneratedProjectPlan, String> {
    let cfg = load_full_prism_config(workspace_root)?;
    // Plan generation runs as role `planner`: `[roles.planner]` may name its own harness.
    let planner = prism_core::planner_agent(&cfg);
    let registry = prism_core::CliHarnessRegistry::from_prism_config(&cfg, resolve_prism_binary())
        .with_workspace_root(workspace_root);
    let adapter = registry
        .cli_adapter(&planner.pair.harness)
        .map_err(|e| e.to_string())?;
    let scratch = ScratchDir::create()
        .map_err(|e| format!("failed to create a scratch directory for the planner: {e}"))?;
    let stage_dir = workspace_root.join(prism_core::PLAN_STAGE_REL_DIR);
    prism_core::generate_plan_with(
        &cfg,
        adapter.as_ref(),
        req,
        scratch.path(),
        DEFAULT_PLAN_PARALLELISM,
        progress,
        &prism_core::PlanOptions {
            prompt_root: workspace_root,
            stage_dir: Some(&stage_dir),
            resume,
            registry: Some(&registry),
            cancel: Some(cancel),
        },
    )
    .map_err(|e| plan_error_text(&e))
    .and_then(|plan| tag_imported_scope(plan, req))
}

/// A plan made for one scope of an imported repository carries the scope on its milestones and
/// tickets (as `prism import --scope` does).
fn tag_imported_scope(
    mut plan: GeneratedProjectPlan,
    req: &GenerateProjectPlanRequest,
) -> Result<GeneratedProjectPlan, String> {
    if let (Some(root), Some(id)) = (req.import_root.as_deref(), req.import_scope.as_deref()) {
        prism_core::import::tag_plan_with_scope(&mut plan.dag, Path::new(root), id)?;
    }
    Ok(plan)
}

/// What the planner could not do, in one line. A cancel is plain; anything else says what was
/// kept and that Continue picks it up.
fn plan_error_text(err: &prism_core::plan_gen::PlanGenError) -> String {
    if matches!(err, prism_core::plan_gen::PlanGenError::Cancelled) {
        return CANCELLED_PLANNING.to_string();
    }
    format!("{err}. What was finished is kept; choose \"Continue\" to pick up from there.")
}

/// The words of a cancelled plan; the window looks for them to tell a cancel from a failure.
pub const CANCELLED_PLANNING: &str = "Planning was cancelled. Nothing was created.";

/// Settings for the planner calls the wizard makes: the built-in defaults with the harness the
/// person chose in the wizard, whatever project happens to be open.
pub fn wizard_planner_config(harness: &str) -> PrismConfig {
    // `PRISM_WIZARD_CUSTOM_BINARY` names the program of a "custom" harness, for the desktop tests
    // that stand a stub planner in for a model.
    let custom = std::env::var("PRISM_WIZARD_CUSTOM_BINARY").ok();
    wizard_planner_config_with(harness, custom.as_deref())
}

/// [`wizard_planner_config`] with the "custom" harness's program given.
pub fn wizard_planner_config_with(harness: &str, custom_binary: Option<&str>) -> PrismConfig {
    let mut cfg = default_prism_config();
    cfg.harness.active = harness.trim().to_string();
    cfg.harness.binary_path = if cfg.harness.active.eq_ignore_ascii_case("custom") {
        custom_binary
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .map(str::to_string)
    } else {
        None
    };
    cfg
}

/// Plan generation with the wizard's own choices: `req.harness` and the models in the request,
/// the built-in prompts and default settings, with prompts and stage files in `plan_home` (an
/// app data folder) instead of the project that happens to be open.
pub fn generate_wizard_project_plan(
    plan_home: &Path,
    req: &GenerateProjectPlanRequest,
    resume: bool,
    progress: &(dyn Fn(PlanProgress) + Sync),
    cancel: &prism_core::clone::CancelFlag,
) -> Result<GeneratedProjectPlan, String> {
    let cfg = wizard_planner_config(&req.harness);
    let planner = prism_core::planner_agent(&cfg);
    let registry = prism_core::CliHarnessRegistry::from_prism_config(&cfg, resolve_prism_binary())
        .with_workspace_root(plan_home);
    let adapter = registry
        .cli_adapter(&planner.pair.harness)
        .map_err(|e| e.to_string())?;
    let scratch = ScratchDir::create()
        .map_err(|e| format!("failed to create a scratch directory for the planner: {e}"))?;
    let prompt_root = plan_home.join("prompts-home");
    std::fs::create_dir_all(&prompt_root).map_err(|e| e.to_string())?;
    let stage_dir = plan_home.join("plan-gen");
    prism_core::generate_plan_with(
        &cfg,
        adapter.as_ref(),
        req,
        scratch.path(),
        DEFAULT_PLAN_PARALLELISM,
        progress,
        &prism_core::PlanOptions {
            prompt_root: &prompt_root,
            stage_dir: Some(&stage_dir),
            resume,
            registry: Some(&registry),
            cancel: Some(cancel),
        },
    )
    .map_err(|e| plan_error_text(&e))
    .and_then(|plan| tag_imported_scope(plan, req))
}

/// What the wizard shows after the plan: the person's checks and answers go into the
/// specification and the slices' acceptance criteria (see
/// [`prism_core::plan_gen::apply_plan_decisions_with`]).
pub fn apply_workspace_plan_decisions(
    workspace_root: &Path,
    plan: GeneratedProjectPlan,
    decisions: &prism_core::decisions::PlanDecisions,
) -> Result<GeneratedProjectPlan, String> {
    let cfg = load_full_prism_config(workspace_root)?;
    let planner = prism_core::planner_agent(&cfg);
    let registry = prism_core::CliHarnessRegistry::from_prism_config(&cfg, resolve_prism_binary())
        .with_workspace_root(workspace_root);
    let adapter = registry
        .cli_adapter(&planner.pair.harness)
        .map_err(|e| e.to_string())?;
    let scratch = ScratchDir::create()
        .map_err(|e| format!("failed to create a scratch directory for the planner: {e}"))?;
    Ok(prism_core::plan_gen::apply_plan_decisions_with(
        &cfg,
        adapter.as_ref(),
        plan,
        decisions,
        scratch.path(),
        &|_| {},
        &prism_core::PlanOptions {
            prompt_root: workspace_root,
            stage_dir: None,
            resume: false,
            registry: Some(&registry),
            cancel: None,
        },
    ))
}

/// The wizard's own planner for the calls after the plan (the person's answers, sharper
/// wording): the harness the person chose in the wizard, the built-in prompts and default
/// settings, never the open project's. Returns its settings, harness registry and the harness
/// name the planner role uses.
pub fn wizard_planner(
    plan_home: &Path,
    harness: &str,
) -> (PrismConfig, prism_core::CliHarnessRegistry, String) {
    let cfg = wizard_planner_config(harness);
    let registry = prism_core::CliHarnessRegistry::from_prism_config(&cfg, resolve_prism_binary())
        .with_workspace_root(plan_home);
    let name = prism_core::planner_agent(&cfg).pair.harness;
    (cfg, registry, name)
}

/// [`apply_workspace_plan_decisions`] with the wizard's harness (the plan itself names the model
/// that wrote it, and that model carries the answers into the slices).
pub fn apply_wizard_plan_decisions(
    plan_home: &Path,
    harness: &str,
    plan: GeneratedProjectPlan,
    decisions: &prism_core::decisions::PlanDecisions,
) -> Result<GeneratedProjectPlan, String> {
    let (cfg, registry, name) = wizard_planner(plan_home, harness);
    let adapter = registry.cli_adapter(&name).map_err(|e| e.to_string())?;
    let scratch = ScratchDir::create()
        .map_err(|e| format!("failed to create a scratch directory for the planner: {e}"))?;
    let prompt_root = plan_home.join("prompts-home");
    std::fs::create_dir_all(&prompt_root).map_err(|e| e.to_string())?;
    Ok(prism_core::plan_gen::apply_plan_decisions_with(
        &cfg,
        adapter.as_ref(),
        plan,
        decisions,
        scratch.path(),
        &|_| {},
        &prism_core::PlanOptions {
            prompt_root: &prompt_root,
            stage_dir: None,
            resume: false,
            registry: Some(&registry),
            cancel: None,
        },
    ))
}

/// [`suggest_workspace_rewrites`] with the wizard's harness and planning model.
pub fn suggest_wizard_rewrites(
    plan_home: &Path,
    harness: &str,
    planning_model: &str,
    project_name: &str,
    answers: &[prism_core::decisions::VagueAnswer],
    already_used: usize,
) -> Result<Vec<prism_core::decisions::RewriteSuggestion>, String> {
    let prompt_root = plan_home.join("prompts-home");
    std::fs::create_dir_all(&prompt_root).map_err(|e| e.to_string())?;
    let words = prism_core::decisions::VagueWords::load(&prompt_root);
    if words
        .vague_answers(
            answers,
            prism_core::decisions::MAX_REWRITES_PER_SESSION.saturating_sub(already_used),
        )
        .is_empty()
    {
        return Ok(Vec::new());
    }
    let (cfg, registry, name) = wizard_planner(plan_home, harness);
    let adapter = registry.cli_adapter(&name).map_err(|e| e.to_string())?;
    let scratch = ScratchDir::create()
        .map_err(|e| format!("failed to create a scratch directory for the planner: {e}"))?;
    prism_core::plan_gen::suggest_rewrites_on(
        &cfg,
        adapter.as_ref(),
        project_name,
        answers,
        already_used,
        planning_model,
        scratch.path(),
        &prism_core::PlanOptions {
            prompt_root: &prompt_root,
            stage_dir: None,
            resume: false,
            registry: Some(&registry),
            cancel: None,
        },
    )
    .map_err(|e| e.to_string())
}

/// Sharper versions of vague discovery answers (at most 3 per wizard session).
pub fn suggest_workspace_rewrites(
    workspace_root: &Path,
    project_name: &str,
    answers: &[prism_core::decisions::VagueAnswer],
    already_used: usize,
) -> Result<Vec<prism_core::decisions::RewriteSuggestion>, String> {
    let cfg = load_full_prism_config(workspace_root)?;
    let words = prism_core::decisions::VagueWords::load(workspace_root);
    // Nothing vague: no model is needed (and none is started).
    if words
        .vague_answers(
            answers,
            prism_core::decisions::MAX_REWRITES_PER_SESSION.saturating_sub(already_used),
        )
        .is_empty()
    {
        return Ok(Vec::new());
    }
    let planner = prism_core::planner_agent(&cfg);
    let registry = prism_core::CliHarnessRegistry::from_prism_config(&cfg, resolve_prism_binary())
        .with_workspace_root(workspace_root);
    let adapter = registry
        .cli_adapter(&planner.pair.harness)
        .map_err(|e| e.to_string())?;
    let scratch = ScratchDir::create()
        .map_err(|e| format!("failed to create a scratch directory for the planner: {e}"))?;
    prism_core::plan_gen::suggest_rewrites_with(
        &cfg,
        adapter.as_ref(),
        project_name,
        answers,
        already_used,
        scratch.path(),
        &prism_core::PlanOptions {
            prompt_root: workspace_root,
            stage_dir: None,
            resume: false,
            registry: Some(&registry),
            cancel: None,
        },
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn apply_plan_decisions(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    plan: GeneratedProjectPlan,
    decisions: prism_core::decisions::PlanDecisions,
    harness: Option<String>,
    workspace_root: Option<String>,
) -> Result<GeneratedProjectPlan, String> {
    let root = state.resolve_root(workspace_root)?;
    let plan_home = wizard_plan_home(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        // The wizard names its harness: the answers are written in with it, not the open project's.
        match harness.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
            Some(harness) => apply_wizard_plan_decisions(&plan_home, harness, plan, &decisions),
            None => apply_workspace_plan_decisions(&root, plan, &decisions),
        }
    })
    .await
    .map_err(|e| format!("applying the decisions failed: {e}"))?
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn suggest_rewrites(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_name: String,
    answers: Vec<prism_core::decisions::VagueAnswer>,
    already_used: Option<usize>,
    harness: Option<String>,
    planning_model: Option<String>,
    workspace_root: Option<String>,
) -> Result<Vec<prism_core::decisions::RewriteSuggestion>, String> {
    let root = state.resolve_root(workspace_root)?;
    let plan_home = wizard_plan_home(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        match harness.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
            Some(harness) => suggest_wizard_rewrites(
                &plan_home,
                harness,
                planning_model.as_deref().unwrap_or(""),
                &project_name,
                &answers,
                already_used.unwrap_or(0),
            ),
            None => suggest_workspace_rewrites(
                &root,
                &project_name,
                &answers,
                already_used.unwrap_or(0),
            ),
        }
    })
    .await
    .map_err(|e| format!("suggesting rewrites failed: {e}"))?
}

/// The spending cap, what was spent, the planner's proposal and the open budget requests.
#[tauri::command]
async fn get_budget(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<prism_core::budget::BudgetView, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        Ok(prism_core::budget::view(&root))
    })
    .await
}

/// Settings save: `usd` is the cap, `-1` unlimited. A person's action.
#[tauri::command]
async fn set_run_cap(
    state: State<'_, AppState>,
    usd: f64,
    workspace_root: Option<String>,
) -> Result<prism_core::budget::BudgetView, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let lock = state.mutation_lock(&root);
        let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        prism_core::budget::set_cap(&root, usd)?;
        Ok(prism_core::budget::view(&root))
    })
    .await
}

/// "Approve cap" on the planner's proposal (optionally with an edited amount). A person's action.
#[tauri::command]
async fn approve_budget_proposal(
    state: State<'_, AppState>,
    usd: Option<f64>,
    workspace_root: Option<String>,
) -> Result<prism_core::budget::BudgetView, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        prism_core::budget::approve_proposal(&root, usd)?;
        Ok(prism_core::budget::view(&root))
    })
    .await
}

/// The pause card's "Raise cap to $Y". A person's action; Resume continues the run.
#[tauri::command]
async fn raise_run_cap(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<prism_core::budget::BudgetView, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        prism_core::budget::raise_cap(&root)?;
        Ok(prism_core::budget::view(&root))
    })
    .await
}

/// Settings: switch cost tracking and limits on or off. A person's action.
#[tauri::command]
async fn set_budget_enabled(
    state: State<'_, AppState>,
    enabled: bool,
    workspace_root: Option<String>,
) -> Result<prism_core::budget::BudgetView, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        prism_core::budget::set_enabled(&root, enabled)?;
        Ok(prism_core::budget::view(&root))
    })
    .await
}

/// The price source, when it was fetched, and the prices of this project's roles. `refresh` is
/// `cache` (never the network), `stale` (fetch when due) or `force`; a fetch is bounded and
/// failing only adds a note.
#[tauri::command]
async fn get_pricing(
    state: State<'_, AppState>,
    refresh: String,
    workspace_root: Option<String>,
) -> Result<prism_core::pricing::PricingView, String> {
    let root = state.resolve_root(workspace_root)?;
    let mode = match refresh.as_str() {
        "force" => prism_core::pricing::Refresh::Force,
        "stale" => prism_core::pricing::Refresh::IfStale,
        _ => prism_core::pricing::Refresh::CacheOnly,
    };
    tauri::async_runtime::spawn_blocking(move || {
        prism_core::pricing::workspace_view(&root, mode, &prism_core::pricing::Env::for_user())
    })
    .await
    .map_err(|e| format!("reading prices failed: {e}"))?
}

/// Settings: choose where prices come from (`models.dev`, `aws`, `url`, `file`, `none`).
#[tauri::command]
async fn set_pricing_source(
    state: State<'_, AppState>,
    source: String,
    url: Option<String>,
    workspace_root: Option<String>,
) -> Result<prism_core::pricing::PricingView, String> {
    let root = state.resolve_root(workspace_root)?;
    let parsed = prism_core::config::PricingSource::parse(&source)
        .ok_or_else(|| format!("unknown price source '{source}'"))?;
    tauri::async_runtime::spawn_blocking(move || {
        prism_core::pricing::set_source(&root, parsed, url.as_deref())?;
        prism_core::pricing::workspace_view(
            &root,
            prism_core::pricing::Refresh::IfStale,
            &prism_core::pricing::Env::for_user(),
        )
    })
    .await
    .map_err(|e| format!("saving the price source failed: {e}"))?
}

/// Settings: type a price (USD per million tokens) for a model into `.prism/pricing.toml`;
/// `clear` removes it instead.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn set_price_override(
    state: State<'_, AppState>,
    harness: String,
    model: String,
    input: Option<f64>,
    output: Option<f64>,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
    clear: bool,
    workspace_root: Option<String>,
) -> Result<prism_core::pricing::PricingView, String> {
    let root = state.resolve_root(workspace_root)?;
    tauri::async_runtime::spawn_blocking(move || {
        if clear {
            prism_core::pricing::clear_override(&root, &harness, &model)?;
        } else {
            let entry = prism_core::pricing::OverrideEntry {
                input,
                output,
                cache_read,
                cache_write,
            };
            prism_core::pricing::set_override(&root, &harness, &model, entry)?;
        }
        prism_core::pricing::workspace_view(
            &root,
            prism_core::pricing::Refresh::CacheOnly,
            &prism_core::pricing::Env::for_user(),
        )
    })
    .await
    .map_err(|e| format!("saving the price failed: {e}"))?
}

/// The cost panel's projection: spent, the cost still to come and the total. None with cost
/// tracking off or no plan.
#[tauri::command]
async fn get_cost_projection(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<Option<prism_core::budget::CostProjection>, String> {
    let root = state.resolve_root(workspace_root)?;
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = load_full_prism_config(&root)?;
        if !cfg.budget_enabled() {
            return Ok(None);
        }
        let prices = prism_core::pricing::PriceBook::load(
            &root,
            &cfg,
            prism_core::pricing::Refresh::CacheOnly,
            &prism_core::pricing::Env::for_user(),
        );
        Ok(prism_core::budget::projection(&root, &cfg, Some(&prices)))
    })
    .await
    .map_err(|e| format!("projecting the cost failed: {e}"))?
}

/// Approve (optionally with another amount) or decline an agent's budget request.
#[tauri::command]
async fn decide_budget_request(
    state: State<'_, AppState>,
    id: String,
    approve: bool,
    usd: Option<f64>,
    workspace_root: Option<String>,
) -> Result<prism_core::budget::BudgetView, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        if approve {
            prism_core::budget::approve_request(&root, &id, usd)?;
        } else {
            prism_core::budget::decline_request(&root, &id)?;
        }
        Ok(prism_core::budget::view(&root))
    })
    .await
}

/// What PRISM found in a folder the person wants to import (nothing is written).
#[tauri::command]
async fn scan_import_folder(
    path: String,
    paths: Option<Vec<String>>,
    scope: Option<String>,
) -> Result<prism_core::import::Dossier, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = PathBuf::from(path.trim());
        prism_core::import::check_importable(&root, false)?;
        prism_core::import::check_clean_tree(&root)?;
        prism_core::import::scan_with(
            &root,
            &prism_core::import::scan_options_for(
                &root,
                &paths.unwrap_or_default(),
                scope.as_deref(),
            )?,
        )
    })
    .await
    .map_err(|e| format!("scanning the folder failed: {e}"))?
}

#[tauri::command]
async fn generate_project_plan(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    request: GenerateProjectPlanRequest,
    resume: Option<bool>,
    workspace_root: Option<String>,
) -> Result<GeneratedProjectPlan, String> {
    let root = state.resolve_root(workspace_root)?;
    let resume = resume.unwrap_or(false);
    let plan_home = wizard_plan_home(&app)?;
    let cancel = prism_core::clone::CancelFlag::new();
    {
        let mut slot = ACTIVE_WIZARD_PLAN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err("PRISM is already planning a new project.".to_string());
        }
        *slot = Some(cancel.clone());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let emit = |progress: PlanProgress| {
            let _ = app.emit(
                PLAN_PROGRESS_EVENT,
                PlanProgressEvent {
                    message: progress.describe(),
                    progress,
                },
            );
        };
        // The wizard names its harness: plan with its choices, not the open project's settings.
        if !request.harness.trim().is_empty() {
            return generate_wizard_project_plan(&plan_home, &request, resume, &emit, &cancel);
        }
        // Fresh prices for the cost estimate (best effort, bounded; planning itself reads the
        // cache, and with cost tracking off nothing is fetched).
        if let Ok(cfg) = load_full_prism_config(&root) {
            if cfg.budget_enabled() {
                let _ = prism_core::pricing::PriceBook::load(
                    &root,
                    &cfg,
                    prism_core::pricing::Refresh::IfStale,
                    &prism_core::pricing::Env::for_user(),
                );
            }
        }
        generate_workspace_project_plan_with(&root, &request, resume, &emit, &cancel)
    })
    .await
    .map_err(|e| format!("plan generation task failed: {e}"))?;
    *ACTIVE_WIZARD_PLAN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    result
}

/// The cancel flag of the new project being planned, if any (one at a time).
static ACTIVE_WIZARD_PLAN: std::sync::Mutex<Option<prism_core::clone::CancelFlag>> =
    std::sync::Mutex::new(None);

/// Stop planning the new project: it ends before its next planner call and nothing is written
/// (no effect when none is being planned). A planner call already running finishes first.
#[tauri::command]
async fn cancel_project_plan() -> Result<(), String> {
    if let Some(flag) = ACTIVE_WIZARD_PLAN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        flag.cancel();
    }
    Ok(())
}

/// Where the wizard keeps what it plans with: the prompts it reads and the stage results (the
/// outline and each finished area) a failed attempt leaves for "Continue". `PRISM_WIZARD_DRAFT_DIR`
/// moves it with the draft, for the desktop tests.
fn wizard_plan_home(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("PRISM_WIZARD_DRAFT_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir).join("wizard-plan"));
    }
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("wizard-plan"))
        .map_err(|e| e.to_string())
}

/// Plan an increment ("Add to this project") with the harness adapter supplied by the caller (the
/// parity test passes a stub). The request's harness and models win; blank ones fall back to the
/// project's own planning settings. Nothing is written.
pub fn plan_workspace_increment_with<A>(
    workspace_root: &Path,
    req: &prism_core::increment::IncrementRequest,
    adapter: &A,
    registry: Option<&dyn prism_core::agents::HarnessRegistry>,
    progress: &(dyn Fn(PlanProgress) + Sync),
) -> Result<prism_core::increment::IncrementPlan, String>
where
    A: prism_core::HarnessAdapter + Sync,
{
    plan_workspace_increment_cancellable_with(
        workspace_root,
        req,
        adapter,
        registry,
        progress,
        &prism_core::clone::CancelFlag::new(),
    )
}

/// [`plan_workspace_increment_with`] that stops between planner stages once `cancel` is set.
pub fn plan_workspace_increment_cancellable_with<A>(
    workspace_root: &Path,
    req: &prism_core::increment::IncrementRequest,
    adapter: &A,
    registry: Option<&dyn prism_core::agents::HarnessRegistry>,
    progress: &(dyn Fn(PlanProgress) + Sync),
    cancel: &prism_core::clone::CancelFlag,
) -> Result<prism_core::increment::IncrementPlan, String>
where
    A: prism_core::HarnessAdapter + Sync,
{
    let cfg =
        prism_core::increment::config_for_request(load_full_prism_config(workspace_root)?, req);
    prism_core::increment::plan_workspace_increment_cancellable(
        workspace_root,
        &cfg,
        adapter,
        req,
        progress,
        registry,
        false,
        cancel,
    )
}

/// [`plan_workspace_increment_with`] with the project's own harness registry.
pub fn plan_workspace_increment(
    workspace_root: &Path,
    req: &prism_core::increment::IncrementRequest,
    progress: &(dyn Fn(PlanProgress) + Sync),
    cancel: &prism_core::clone::CancelFlag,
) -> Result<prism_core::increment::IncrementPlan, String> {
    let cfg =
        prism_core::increment::config_for_request(load_full_prism_config(workspace_root)?, req);
    // Fresh prices for the estimate (best effort, bounded; planning reads the cache).
    if cfg.budget_enabled() {
        let _ = prism_core::pricing::PriceBook::load(
            workspace_root,
            &cfg,
            prism_core::pricing::Refresh::IfStale,
            &prism_core::pricing::Env::for_user(),
        );
    }
    let planner = prism_core::planner_agent(&cfg);
    let registry = prism_core::CliHarnessRegistry::from_prism_config(&cfg, resolve_prism_binary())
        .with_workspace_root(workspace_root);
    let harness = if req.harness.as_deref().is_some_and(|h| !h.trim().is_empty()) {
        cfg.harness.active.clone()
    } else {
        planner.pair.harness.clone()
    };
    let adapter = registry.cli_adapter(&harness).map_err(|e| e.to_string())?;
    plan_workspace_increment_cancellable_with(
        workspace_root,
        req,
        adapter.as_ref(),
        Some(&registry),
        progress,
        cancel,
    )
}

/// How an applied increment reached the project, and whether a run was started for it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApplyIncrementResult {
    /// `written` (files changed and committed) or `queued` (a run is active and applies it).
    pub mode: String,
    pub commit: Option<String>,
    pub run_started: bool,
    /// Why no run was started, or what happens next.
    pub message: String,
}

/// Add a planned increment to the project: `decisions` (the person's checks and answers) replace
/// the plan's, the increment is written (or queued for an active run) and, with `start_run`, a
/// run is started when none is active. The caller holds the workspace's mutation lock for the
/// write; the run is started after `apply` returns.
pub fn apply_workspace_increment(
    workspace_root: &Path,
    mut plan: prism_core::increment::IncrementPlan,
    decisions: Option<prism_core::decisions::PlanDecisions>,
) -> Result<ApplyIncrementResult, String> {
    use prism_core::increment::ApplyMode;
    // Without the person's answers the planner's own proposals are recorded, tagged as such (what
    // `prism plan extend` does when nothing is decided).
    match decisions {
        Some(decisions) => plan.patch.decisions = decisions,
        None if plan.patch.decisions.is_empty() => {
            plan.patch.decisions = plan.proposals.defaults().normalized();
        }
        None => {}
    }
    let mode = prism_core::increment::apply_increment(workspace_root, &plan)?;
    Ok(match mode {
        ApplyMode::Written { commit } => ApplyIncrementResult {
            mode: "written".into(),
            commit,
            run_started: false,
            message: "Added to the plan.".into(),
        },
        ApplyMode::Queued => ApplyIncrementResult {
            mode: "queued".into(),
            commit: None,
            run_started: false,
            message: "A run is active; it adds the increment at its next safe point.".into(),
        },
    })
}

#[tauri::command]
async fn plan_project_increment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    request: prism_core::increment::IncrementRequest,
    workspace_root: Option<String>,
) -> Result<prism_core::increment::IncrementPlan, String> {
    let root = state.resolve_root(workspace_root)?;
    let cancel = prism_core::clone::CancelFlag::new();
    {
        let mut slot = ACTIVE_INCREMENT_PLAN
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err("PRISM is already planning an addition.".to_string());
        }
        *slot = Some(cancel.clone());
    }
    let result = blocking(move || {
        let emit = |progress: PlanProgress| {
            let _ = app.emit(
                PLAN_PROGRESS_EVENT,
                PlanProgressEvent {
                    message: progress.describe(),
                    progress,
                },
            );
        };
        plan_workspace_increment(&root, &request, &emit, &cancel)
    })
    .await;
    *ACTIVE_INCREMENT_PLAN
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    result
}

/// The cancel flag of the addition being planned, if any (one at a time).
static ACTIVE_INCREMENT_PLAN: std::sync::Mutex<Option<prism_core::clone::CancelFlag>> =
    std::sync::Mutex::new(None);

/// Stop planning an addition: it ends before its next planner call and nothing is written (no
/// effect when none is being planned). A planner call already running finishes first.
#[tauri::command]
async fn cancel_project_increment() -> Result<(), String> {
    if let Some(flag) = ACTIVE_INCREMENT_PLAN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        flag.cancel();
    }
    Ok(())
}

#[tauri::command]
async fn apply_project_increment(
    state: State<'_, AppState>,
    plan: prism_core::increment::IncrementPlan,
    decisions: Option<prism_core::decisions::PlanDecisions>,
    start_run: bool,
    workspace_root: Option<String>,
    consumed_feedback_ids: Option<Vec<String>>,
) -> Result<ApplyIncrementResult, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root)?;
        let mut result = {
            let lock = state.mutation_lock(&root);
            let _serial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            apply_workspace_increment(&root, plan, decisions)?
        };
        // Notes that were planned as part of this work leave the waiting list now that it is in.
        if let Some(ids) = consumed_feedback_ids.filter(|ids| !ids.is_empty()) {
            if let Ok(mut map) = state.runtime_by_workspace.lock() {
                if let Some(runtime) = map.get_mut(&root) {
                    for item in &mut runtime.feedback_queue {
                        if ids.contains(&item.id) {
                            item.status = "dispatched".into();
                        }
                    }
                }
            }
        }
        if start_run && result.mode == "written" {
            let pause_flag = {
                let mut flags = state
                    .pause_flags
                    .lock()
                    .map_err(|_| "failed to lock pause_flags".to_string())?;
                flags
                    .entry(root.clone())
                    .or_insert_with(|| Arc::new(AtomicBool::new(false)))
                    .clone()
            };
            match start_workspace_run(&root, 2, pause_flag) {
                Ok(started) => {
                    result.run_started = started.started;
                    result.message = started.message;
                }
                Err(err) => {
                    result.message = format!("Added to the plan, but the run did not start: {err}");
                }
            }
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // the command's arguments are the window's call
async fn dispatch_planning_chat(
    state: State<'_, AppState>,
    prompt: String,
    ticket_ids: Option<Vec<String>>,
    context_kind: Option<String>,
    workspace_root: Option<String>,
    import_dir: Option<String>,
    import_paths: Option<Vec<String>>,
    import_scope: Option<String>,
) -> Result<PlanningChatResponse, String> {
    let root = state.resolve_root(workspace_root)?;
    let is_wizard_context = matches!(
        context_kind.as_deref(),
        Some("setup_wizard") | Some("discovery")
    );
    let queued_to_send: Vec<QueuedFeedbackItem> = if is_wizard_context {
        Vec::new()
    } else {
        let map = state
            .runtime_by_workspace
            .lock()
            .map_err(|_| "failed to lock runtime_by_workspace".to_string())?;
        let queue = map
            .get(&root)
            .map(|r| r.feedback_queue.clone())
            .unwrap_or_default();
        queue
            .into_iter()
            .filter(|item| {
                item.status == "queued"
                    && match &ticket_ids {
                        Some(ids) if !ids.is_empty() => ids.contains(&item.ticket_id),
                        _ => true,
                    }
            })
            .collect()
    };

    let bg_root = root.clone();
    let bg_prompt = prompt.clone();
    let bg_queue = queued_to_send.clone();
    let bg_ctx = context_kind.clone();
    let bg_import = import_dir.map(PathBuf::from);
    let bg_import_paths = import_paths.unwrap_or_default();
    let mut response = tauri::async_runtime::spawn_blocking(move || {
        dispatch_workspace_planning_chat(
            &bg_root,
            &bg_prompt,
            &bg_queue,
            bg_ctx.as_deref(),
            bg_import.as_deref(),
            &bg_import_paths,
            import_scope.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("planning chat task failed: {e}"))??;

    let updated_queue = {
        let mut map = state
            .runtime_by_workspace
            .lock()
            .map_err(|_| "failed to lock runtime_by_workspace".to_string())?;
        let runtime = map.entry(root).or_default();
        for item in &mut runtime.feedback_queue {
            if response.dispatched_feedback_ids.contains(&item.id) {
                item.status = "dispatched".into();
            }
        }
        runtime.feedback_queue.clone()
    };
    response.updated_queue = updated_queue;
    Ok(response)
}

// ---------------------------------------------------------------------------------------------
// Prompt and agent files (Settings)
// ---------------------------------------------------------------------------------------------

/// One prompt or agent file for the Settings editor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptFileContent {
    pub path: String,
    pub content: String,
    /// The factory default, when PRISM has one for this file.
    pub default_content: Option<String>,
    /// Line diff against the factory default (`-` default, `+` this workspace); empty when equal.
    pub diff: String,
}

fn prompt_file_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim().trim_start_matches("./").replace('\\', "/");
    let allowed = (rel.starts_with(".prism/prompts/") || rel.starts_with(".prism/agents/"))
        && rel.ends_with(".md")
        && !rel.split('/').any(|part| part == ".." || part.is_empty());
    if !allowed {
        return Err(format!(
            "`{rel}` is not a prompt or agent file (.prism/prompts/**.md or .prism/agents/*.md)"
        ));
    }
    Ok(root.join(rel))
}

/// Every prompt and agent file with its status (`default` | `modified` | `missing` | `custom`).
pub fn list_workspace_prompt_files(root: &Path) -> Vec<prism_core::prompts::PromptFileStatus> {
    // Listing is reading: a folder with no PRISM project is not written to (the files appear
    // when a project is created or imported).
    if root.join("prism.config.toml").is_file() {
        prism_core::prompts::ensure_files(root);
    }
    prism_core::prompts::list_files(root)
}

pub fn read_workspace_prompt_file(root: &Path, rel: &str) -> Result<PromptFileContent, String> {
    let path = prompt_file_path(root, rel)?;
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    let def = prism_core::prompts::template_def(rel);
    Ok(PromptFileContent {
        path: rel.to_string(),
        diff: def
            .map(|d| prism_core::prompts::line_diff(d.default, &content))
            .unwrap_or_default(),
        default_content: def.map(|d| d.default.to_string()),
        content,
    })
}

pub fn save_workspace_prompt_file(
    root: &Path,
    rel: &str,
    content: &str,
) -> Result<PromptFileContent, String> {
    let path = prompt_file_path(root, rel)?;
    if content.trim().is_empty() {
        return Err(
            "An empty file would be replaced by the factory default; restore it instead.".into(),
        );
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    read_workspace_prompt_file(root, rel)
}

/// Restore one file (or, with `None`, every file) to its factory default: the only action that
/// replaces an edited file. Returns the files restored.
pub fn restore_workspace_prompt_files(
    root: &Path,
    rel: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut restored = Vec::new();
    match rel {
        Some(rel) => {
            let def = prism_core::prompts::template_def(rel)
                .ok_or_else(|| format!("PRISM has no factory default for `{rel}`"))?;
            prism_core::prompts::restore_default(root, def).map_err(|e| e.to_string())?;
            restored.push(def.path.to_string());
        }
        None => {
            for def in prism_core::prompts::TEMPLATES {
                let current = std::fs::read_to_string(root.join(def.path)).ok();
                if current.as_deref() != Some(def.default) {
                    prism_core::prompts::restore_default(root, def).map_err(|e| e.to_string())?;
                    restored.push(def.path.to_string());
                }
            }
        }
    }
    Ok(restored)
}

#[tauri::command]
async fn list_prompt_files(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<Vec<prism_core::prompts::PromptFileStatus>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        Ok(list_workspace_prompt_files(
            &state.resolve_root(workspace_root)?,
        ))
    })
    .await
}

#[tauri::command]
async fn read_prompt_file(
    state: State<'_, AppState>,
    path: String,
    workspace_root: Option<String>,
) -> Result<PromptFileContent, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        read_workspace_prompt_file(&state.resolve_root(workspace_root)?, &path)
    })
    .await
}

#[tauri::command]
async fn save_prompt_file(
    state: State<'_, AppState>,
    path: String,
    content: String,
    workspace_root: Option<String>,
) -> Result<PromptFileContent, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        save_workspace_prompt_file(&state.resolve_root(workspace_root)?, &path, &content)
    })
    .await
}

#[tauri::command]
async fn restore_prompt_files(
    state: State<'_, AppState>,
    path: Option<String>,
    workspace_root: Option<String>,
) -> Result<Vec<String>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        restore_workspace_prompt_files(&state.resolve_root(workspace_root)?, path.as_deref())
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// Workflow templates
// ---------------------------------------------------------------------------------------------

/// The templates available to a workspace, which one it uses, and whether a run blocks changes.
#[derive(Debug, Clone, Serialize)]
pub struct WorkflowListing {
    pub workflows: Vec<prism_core::workflow::WorkflowSummary>,
    pub applied: Option<String>,
    pub run_active: bool,
    pub default_id: String,
}

pub fn list_workspace_workflows(root: Option<&Path>) -> WorkflowListing {
    let user_dir = prism_core::workflow::default_user_dir();
    // Without a workspace (the wizard of a first project) only the user-level and factory
    // templates exist.
    let none = std::env::temp_dir().join("prism-no-workspace");
    let base = root.unwrap_or(&none);
    WorkflowListing {
        workflows: prism_core::workflow::list_summaries(base, user_dir.as_deref()),
        applied: prism_core::workflow::read_applied(base).map(|a| a.id),
        run_active: prism_core::active_run_pid(base).is_some(),
        default_id: prism_core::workflow::DEFAULT_WORKFLOW.to_string(),
    }
}

pub fn apply_workspace_workflow(
    root: &Path,
    id: &str,
    params: &BTreeMap<String, Vec<String>>,
) -> Result<prism_core::workflow::ApplyReport, String> {
    let user_dir = prism_core::workflow::default_user_dir();
    prism_core::workflow::apply(root, user_dir.as_deref(), id, params).map_err(|e| e.to_string())
}

pub fn save_workspace_workflow(
    root: &Path,
    name: &str,
    description: &str,
    in_workspace: bool,
) -> Result<String, String> {
    let id = prism_core::scaffold::slugify(name);
    let user_dir = prism_core::workflow::default_user_dir();
    let target = if in_workspace {
        prism_core::workflow::Target::Workspace
    } else {
        prism_core::workflow::Target::User
    };
    prism_core::workflow::save(root, user_dir.as_deref(), &id, name, description, target)
        .map_err(|e| e.to_string())?;
    Ok(id)
}

pub fn export_workspace_workflow(root: &Path, id: &str, dest: &str) -> Result<String, String> {
    let user_dir = prism_core::workflow::default_user_dir();
    let dest = if dest.trim().is_empty() {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("no destination given and no home folder to default to")?;
        let downloads = home.join("Downloads");
        let base = if downloads.is_dir() { downloads } else { home };
        base.join(format!("{id}.zip"))
    } else {
        PathBuf::from(dest.trim())
    };
    prism_core::workflow::export(root, user_dir.as_deref(), id, &dest)
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

pub fn import_workspace_workflow(
    root: &Path,
    path: &str,
    in_workspace: bool,
) -> Result<String, String> {
    let user_dir = prism_core::workflow::default_user_dir();
    let target = if in_workspace {
        prism_core::workflow::Target::Workspace
    } else {
        prism_core::workflow::Target::User
    };
    prism_core::workflow::import(
        root,
        user_dir.as_deref(),
        Path::new(path.trim()),
        target,
        false,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_addons(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<Vec<prism_core::pack_ui::Addon>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = state.resolve_root(workspace_root).ok();
        Ok(prism_core::pack_ui::list_addons(root.as_deref()))
    })
    .await
}

/// The Approve button of the Add-ons list: pins the pack as it is now.
#[tauri::command]
async fn approve_addon(
    state: State<'_, AppState>,
    id: String,
    workspace_root: Option<String>,
) -> Result<prism_core::pack_ui::Addon, String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = state.resolve_root(workspace_root).ok();
        prism_core::pack_ui::approve_addon(root.as_deref(), &id)
    })
    .await
}

#[tauri::command]
async fn get_gate_brief(
    state: State<'_, AppState>,
    ticket_id: String,
    workspace_root: Option<String>,
) -> Result<Option<prism_core::pack_ui::GateBrief>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = state.resolve_root(workspace_root)?;
        Ok(prism_core::pack_ui::gate_brief(&root, &ticket_id))
    })
    .await
}

#[tauri::command]
async fn get_ticket_evidence(
    state: State<'_, AppState>,
    ticket_id: String,
    workspace_root: Option<String>,
) -> Result<Vec<prism_core::pack_ui::EvidenceRow>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = state.resolve_root(workspace_root)?;
        Ok(prism_core::pack_ui::ticket_evidence(&root, &ticket_id))
    })
    .await
}

#[tauri::command]
async fn list_workflows(
    state: State<'_, AppState>,
    workspace_root: Option<String>,
) -> Result<WorkflowListing, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        let root = state.resolve_root(workspace_root).ok();
        Ok(list_workspace_workflows(root.as_deref()))
    })
    .await
}

#[tauri::command]
async fn apply_workflow(
    state: State<'_, AppState>,
    id: String,
    params: Option<BTreeMap<String, Vec<String>>>,
    workspace_root: Option<String>,
) -> Result<prism_core::workflow::ApplyReport, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        apply_workspace_workflow(
            &state.resolve_root(workspace_root)?,
            &id,
            &params.unwrap_or_default(),
        )
    })
    .await
}

#[tauri::command]
async fn save_workflow(
    state: State<'_, AppState>,
    name: String,
    description: Option<String>,
    in_workspace: Option<bool>,
    workspace_root: Option<String>,
) -> Result<String, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        save_workspace_workflow(
            &state.resolve_root(workspace_root)?,
            &name,
            description.as_deref().unwrap_or_default(),
            in_workspace.unwrap_or(false),
        )
    })
    .await
}

#[tauri::command]
async fn export_workflow(
    state: State<'_, AppState>,
    id: String,
    dest: Option<String>,
    workspace_root: Option<String>,
) -> Result<String, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        export_workspace_workflow(
            &state.resolve_root(workspace_root)?,
            &id,
            dest.as_deref().unwrap_or_default(),
        )
    })
    .await
}

#[tauri::command]
async fn import_workflow(
    state: State<'_, AppState>,
    path: String,
    in_workspace: Option<bool>,
    workspace_root: Option<String>,
) -> Result<String, String> {
    let state = state.inner().clone();
    blocking(move || {
        let state = &state;
        import_workspace_workflow(
            &state.resolve_root(workspace_root)?,
            &path,
            in_workspace.unwrap_or(false),
        )
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// Prerequisites
// ---------------------------------------------------------------------------------------------

/// Check the given prerequisites on this computer (the wizard, before a project exists) or, with
/// `None`, the ones of the open workspace's plan.
pub fn check_workspace_prerequisites(
    root: &Path,
    prerequisites: Option<Vec<prism_core::dag::Prerequisite>>,
) -> Result<Vec<prism_core::PrerequisiteStatus>, String> {
    match prerequisites {
        None => prism_core::doctor(root).map_err(|e| e.to_string()),
        Some(prerequisites) => {
            let scratch = ScratchDir::create().map_err(|e| e.to_string())?;
            let dag = TicketDag {
                project_id: "check".into(),
                project_name: "check".into(),
                project_summary: String::new(),
                domain_profile: None,
                architectural_layers: Vec::new(),
                output_layers: Vec::new(),
                tickets: Vec::new(),
                milestones: Vec::new(),
                setup_commands: Vec::new(),
                prerequisites,
                ignore_patterns: Vec::new(),
                scaffold: None,
                conventions: Default::default(),
            };
            Ok(prism_core::check_prerequisites(
                scratch.path(),
                &dag,
                &ShellCommandRunner,
            ))
        }
    }
}

#[tauri::command]
async fn check_prerequisites(
    state: State<'_, AppState>,
    prerequisites: Option<Vec<prism_core::dag::Prerequisite>>,
    workspace_root: Option<String>,
) -> Result<Vec<prism_core::PrerequisiteStatus>, String> {
    let root = state.resolve_root(workspace_root)?;
    tauri::async_runtime::spawn_blocking(move || {
        check_workspace_prerequisites(&root, prerequisites)
    })
    .await
    .map_err(|e| format!("prerequisite check failed: {e}"))?
}

// ---------------------------------------------------------------------------------------------
// Window size and position (a per-user preference, never part of a project)
// ---------------------------------------------------------------------------------------------

/// Where the window was when it was last closed (logical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

/// The "Window" settings, kept in the app's own configuration folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPrefs {
    #[serde(default = "default_window_width")]
    pub default_width: u32,
    #[serde(default = "default_window_height")]
    pub default_height: u32,
    /// Reopen where and as large as the window was closed.
    #[serde(default = "yes")]
    pub remember_geometry: bool,
    /// Reopen maximised when it was closed maximised.
    #[serde(default)]
    pub reopen_maximized: bool,
    #[serde(default)]
    pub last: Option<SavedGeometry>,
    /// Planning suggestions (sharper answers, edge-case questions, "how we'll know it works")
    /// are off for experts. An app-wide setting; kept with the window settings file.
    #[serde(default)]
    pub skip_suggestions: bool,
    /// Flash the taskbar and show a system notification when the build needs the person or
    /// finishes while the window is not focused.
    #[serde(default = "yes")]
    pub attention_alerts: bool,
}

pub const MIN_WINDOW_WIDTH: u32 = 1024;
pub const MIN_WINDOW_HEIGHT: u32 = 640;

fn default_window_width() -> u32 {
    1920
}
fn default_window_height() -> u32 {
    1080
}
fn yes() -> bool {
    true
}

impl Default for WindowPrefs {
    fn default() -> Self {
        Self {
            default_width: default_window_width(),
            default_height: default_window_height(),
            remember_geometry: true,
            reopen_maximized: false,
            last: None,
            skip_suggestions: false,
            attention_alerts: true,
        }
    }
}

/// A monitor's usable area in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Where and how large the window opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

/// Decide the opening geometry.
///
/// A remembered geometry is used when it still fits on one of the monitors. Otherwise the window
/// opens at the default size, centred on the primary monitor; when that monitor's usable area
/// is no larger than the default size in either direction, it opens at about 85% of the area, so
/// PRISM never fills the screen on its own. The size never goes below the minimum, and the
/// window is maximised only when the user asked for that and closed it maximised.
pub fn initial_window_placement(
    prefs: &WindowPrefs,
    monitors: &[ScreenArea],
    primary: usize,
) -> WindowPlacement {
    let fits = |g: &SavedGeometry| {
        g.width >= MIN_WINDOW_WIDTH
            && g.height >= MIN_WINDOW_HEIGHT
            && monitors.iter().any(|m| {
                g.x >= m.x
                    && g.y >= m.y
                    && g.x as i64 + g.width as i64 <= m.x as i64 + m.width as i64
                    && g.y as i64 + g.height as i64 <= m.y as i64 + m.height as i64
            })
    };
    let maximized = prefs.remember_geometry
        && prefs.reopen_maximized
        && prefs.last.is_some_and(|g| g.maximized);
    if let Some(saved) = prefs.last.filter(|g| prefs.remember_geometry && fits(g)) {
        return WindowPlacement {
            x: saved.x,
            y: saved.y,
            width: saved.width,
            height: saved.height,
            maximized,
        };
    }
    let fallback = ScreenArea {
        x: 0,
        y: 0,
        width: prefs.default_width,
        height: prefs.default_height,
    };
    let screen = monitors
        .get(primary)
        .or_else(|| monitors.first())
        .copied()
        .unwrap_or(fallback);
    let wanted_w = prefs.default_width.max(MIN_WINDOW_WIDTH);
    let wanted_h = prefs.default_height.max(MIN_WINDOW_HEIGHT);
    let (width, height) = if screen.width <= wanted_w || screen.height <= wanted_h {
        (
            (screen.width as u64 * 85 / 100) as u32,
            (screen.height as u64 * 85 / 100) as u32,
        )
    } else {
        (wanted_w, wanted_h)
    };
    // Never below the minimum, never larger than the screen itself.
    let width = width
        .max(MIN_WINDOW_WIDTH)
        .min(screen.width.max(MIN_WINDOW_WIDTH));
    let height = height
        .max(MIN_WINDOW_HEIGHT)
        .min(screen.height.max(MIN_WINDOW_HEIGHT));
    WindowPlacement {
        x: screen.x + (screen.width.saturating_sub(width) / 2) as i32,
        y: screen.y + (screen.height.saturating_sub(height) / 2) as i32,
        width,
        height,
        maximized,
    }
}

pub fn load_window_prefs(path: &Path) -> WindowPrefs {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_window_prefs(path: &Path, prefs: &WindowPrefs) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
    std::fs::write(path, format!("{body}\n")).map_err(|e| e.to_string())
}

fn window_prefs_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|dir| dir.join("window.json"))
        .map_err(|e| e.to_string())
}

/// Ask for the person's attention while the window is not focused: the taskbar entry flashes and,
/// when `notify` is set, a system notification appears. The page decides when (never while the
/// window is focused, once per burst) and whether the preference allows it.
#[tauri::command]
async fn attention_alert(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    title: String,
    body: String,
    notify: bool,
) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;
    window
        .request_user_attention(Some(tauri::UserAttentionType::Informational))
        .map_err(|e| e.to_string())?;
    if notify {
        app.notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn get_window_prefs(app: tauri::AppHandle) -> Result<WindowPrefs, String> {
    blocking(move || Ok(load_window_prefs(&window_prefs_path(&app)?))).await
}

#[tauri::command]
async fn set_window_prefs(
    app: tauri::AppHandle,
    prefs: WindowPrefs,
) -> Result<WindowPrefs, String> {
    blocking(move || {
        let path = window_prefs_path(&app)?;
        // The remembered geometry is the app's to keep; Settings only changes the choices.
        let mut next = prefs;
        next.default_width = next.default_width.max(MIN_WINDOW_WIDTH);
        next.default_height = next.default_height.max(MIN_WINDOW_HEIGHT);
        next.last = load_window_prefs(&path).last;
        save_window_prefs(&path, &next)?;
        Ok(next)
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// App settings: recent projects and the last-opened project
// ---------------------------------------------------------------------------------------------

/// How many recent projects are kept.
const MAX_RECENT_PROJECTS: usize = 20;

/// What the app remembers between launches, in `app-settings.json` in its configuration folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    /// Project folders, most recent first.
    #[serde(default)]
    pub recent_projects: Vec<String>,
    /// The project that was open last.
    #[serde(default)]
    pub last_project: Option<String>,
}

/// One recent project as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: String,
    /// The folder's name.
    pub name: String,
    /// Whether the folder still exists.
    pub exists: bool,
}

/// The recent projects and the last-opened one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProjects {
    pub recent: Vec<RecentProject>,
    pub last: Option<String>,
}

pub fn load_app_settings(path: &Path) -> AppSettings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_app_settings(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    prism_core::fs_util::atomic_write(path, format!("{body}\n").as_bytes())
        .map_err(|e| e.to_string())
}

/// Puts `project` first in the recent list (once) and makes it the last-opened project.
pub fn note_project_opened(settings: &mut AppSettings, project: &str) {
    settings.recent_projects.retain(|p| p != project);
    settings.recent_projects.insert(0, project.to_string());
    settings.recent_projects.truncate(MAX_RECENT_PROJECTS);
    settings.last_project = Some(project.to_string());
}

/// Drops `project` from the list; it is no longer the last-opened project either.
pub fn note_project_forgotten(settings: &mut AppSettings, project: &str) {
    settings.recent_projects.retain(|p| p != project);
    if settings.last_project.as_deref() == Some(project) {
        settings.last_project = None;
    }
}

pub fn recent_projects_view(settings: &AppSettings) -> RecentProjects {
    RecentProjects {
        recent: settings
            .recent_projects
            .iter()
            .map(|p| RecentProject {
                path: p.clone(),
                name: Path::new(p)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.clone()),
                exists: Path::new(p).is_dir(),
            })
            .collect(),
        last: settings.last_project.clone(),
    }
}

/// `app-settings.json` in the app's configuration folder (`PRISM_APP_SETTINGS_DIR` moves it, for
/// the desktop tests, so a test run never touches the person's own list of projects).
fn app_settings_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("PRISM_APP_SETTINGS_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir).join("app-settings.json"));
    }
    app.path()
        .app_config_dir()
        .map(|dir| dir.join("app-settings.json"))
        .map_err(|e| e.to_string())
}

/// Best effort: a settings file that cannot be written never fails opening a project.
fn remember_project(app: &tauri::AppHandle, root: &Path) {
    let Ok(path) = app_settings_path(app) else {
        return;
    };
    let mut settings = load_app_settings(&path);
    note_project_opened(&mut settings, &root.to_string_lossy());
    let _ = save_app_settings(&path, &settings);
}

#[tauri::command]
async fn get_recent_projects(app: tauri::AppHandle) -> Result<RecentProjects, String> {
    blocking(move || {
        Ok(recent_projects_view(&load_app_settings(
            &app_settings_path(&app)?,
        )))
    })
    .await
}

/// One card on "Your projects": a remembered or open project and what is known of it right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCard {
    pub path: String,
    /// The project's name when its plan can be read, else the folder's name.
    pub name: String,
    /// Whether the folder still exists.
    pub exists: bool,
    /// Live status read from the plan; `None` when the folder is missing or has no readable plan.
    pub summary: Option<WorkspaceSummary>,
    /// Why there is no summary for a folder that exists (the raw reason, shown behind Details).
    pub problem: Option<String>,
}

/// The cards for `recent` (most recent first) followed by any `extra` open folders not among them.
pub fn project_cards(recent: &[String], extra: &[PathBuf], active: &Path) -> Vec<ProjectCard> {
    let mut paths: Vec<PathBuf> = recent.iter().map(PathBuf::from).collect();
    for e in extra {
        if !paths.contains(e) {
            paths.push(e.clone());
        }
    }
    paths
        .into_iter()
        .map(|path| {
            let folder_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let exists = path.is_dir();
            let (summary, problem) = if !exists {
                (None, None)
            } else {
                match summarize_workspace(&path, path == active) {
                    Ok(s) => (Some(s), None),
                    Err(e) => (None, Some(e)),
                }
            };
            ProjectCard {
                path: path.display().to_string(),
                name: summary
                    .as_ref()
                    .map(|s| s.project_name.clone())
                    .unwrap_or(folder_name),
                exists,
                summary,
                problem,
            }
        })
        .collect()
}

#[tauri::command]
async fn list_your_projects(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<ProjectCard>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let settings = load_app_settings(&app_settings_path(&app)?);
        let active = state
            .active_workspace_root
            .lock()
            .map_err(|_| "failed to lock active_workspace_root".to_string())?
            .clone();
        let known = state
            .known_workspaces
            .lock()
            .map_err(|_| "failed to lock known_workspaces".to_string())?
            .clone();
        Ok(project_cards(&settings.recent_projects, &known, &active))
    })
    .await
}

#[tauri::command]
async fn forget_recent_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project: String,
) -> Result<RecentProjects, String> {
    let state = state.inner().clone();
    blocking(move || {
        // Also off the list of projects opened in this session, so Your projects does not bring it back.
        if let Ok(mut known) = state.known_workspaces.lock() {
            known.retain(|p| p != Path::new(&project));
        }
        let path = app_settings_path(&app)?;
        let mut settings = load_app_settings(&path);
        note_project_forgotten(&mut settings, &project);
        save_app_settings(&path, &settings)?;
        Ok(recent_projects_view(&settings))
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// The new-project wizard: the computer check and the draft
// ---------------------------------------------------------------------------------------------

/// Where the wizard's draft lives: `wizard-draft.json` in the app's configuration folder, next to
/// the recent projects (`PRISM_WIZARD_DRAFT_DIR` moves it, for the desktop tests).
fn wizard_draft_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("PRISM_WIZARD_DRAFT_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir).join("wizard-draft.json"));
    }
    app.path()
        .app_config_dir()
        .map(|dir| dir.join("wizard-draft.json"))
        .map_err(|e| e.to_string())
}

/// The finished plan kept with the draft: `wizard-plan.json` next to `wizard-draft.json`.
fn wizard_plan_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    wizard_draft_path(app).map(|p| p.with_file_name("wizard-plan.json"))
}

/// Largest plan kept with a draft.
const MAX_WIZARD_PLAN_BYTES: usize = 16 * 1024 * 1024;

/// Largest draft kept (the answers are text; this only guards against a runaway value).
const MAX_WIZARD_DRAFT_BYTES: usize = 1024 * 1024;

/// Is this computer ready: Claude Code (installed, signed in when the tool can say), Git, the
/// GitHub CLI and the other AI tools. Never calls a model.
#[tauri::command]
async fn check_computer(
    state: State<'_, AppState>,
    fresh: Option<bool>,
    workspace_root: Option<String>,
) -> Result<prism_core::ComputerCheck, String> {
    let state = state.inner().clone();
    blocking(move || {
        let config = state
            .resolve_root(workspace_root)
            .ok()
            .and_then(|root| PrismConfig::load_from_file(root.join("prism.config.toml")).ok());
        Ok(prism_core::check_computer(
            fresh.unwrap_or(false),
            &|name| config.as_ref().and_then(|c| c.harness_binary_path(name)),
        ))
    })
    .await
}

/// Keeps the wizard's draft (a JSON document the window owns) for the next time New project opens.
#[tauri::command]
async fn save_wizard_draft(app: tauri::AppHandle, draft: serde_json::Value) -> Result<(), String> {
    blocking(move || {
        let body = serde_json::to_string(&draft).map_err(|e| e.to_string())?;
        if body.len() > MAX_WIZARD_DRAFT_BYTES {
            return Err("The draft is too large to keep.".to_string());
        }
        let path = wizard_draft_path(&app)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        prism_core::fs_util::atomic_write(&path, body.as_bytes()).map_err(|e| e.to_string())
    })
    .await
}

/// The kept draft, or `None` when there is none (or it cannot be read).
#[tauri::command]
async fn load_wizard_draft(app: tauri::AppHandle) -> Result<Option<serde_json::Value>, String> {
    blocking(move || {
        let path = wizard_draft_path(&app)?;
        Ok(std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok()))
    })
    .await
}

/// Keeps the finished plan (and what the person decided about it) next to the draft, so closing
/// the wizard on the review step does not lose it.
#[tauri::command]
async fn save_wizard_plan(app: tauri::AppHandle, plan: serde_json::Value) -> Result<(), String> {
    blocking(move || {
        let body = serde_json::to_string(&plan).map_err(|e| e.to_string())?;
        if body.len() > MAX_WIZARD_PLAN_BYTES {
            return Err("The plan is too large to keep.".to_string());
        }
        let path = wizard_plan_file(&app)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        prism_core::fs_util::atomic_write(&path, body.as_bytes()).map_err(|e| e.to_string())
    })
    .await
}

/// The kept plan, or `None` when there is none (or it cannot be read).
#[tauri::command]
async fn load_wizard_plan(app: tauri::AppHandle) -> Result<Option<serde_json::Value>, String> {
    blocking(move || {
        let path = wizard_plan_file(&app)?;
        Ok(std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok()))
    })
    .await
}

/// Deletes the kept draft, the plan kept with it and the stage results of an unfinished plan.
#[tauri::command]
async fn clear_wizard_draft(app: tauri::AppHandle) -> Result<(), String> {
    blocking(move || {
        for path in [wizard_draft_path(&app)?, wizard_plan_file(&app)?] {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        if let Ok(home) = wizard_plan_home(&app) {
            let _ = std::fs::remove_dir_all(home.join("plan-gen"));
        }
        Ok(())
    })
    .await
}

/// Opens the project that was open last, when its folder still exists; `None` otherwise.
#[tauri::command]
async fn reopen_last_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<WorkspaceSnapshot>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let settings = load_app_settings(&app_settings_path(&app)?);
        let Some(last) = settings.last_project.filter(|p| Path::new(p).is_dir()) else {
            return Ok(None);
        };
        open_workspace_at(&state, PathBuf::from(last)).map(Some)
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// Harness detection and the structured model list
// ---------------------------------------------------------------------------------------------

/// Which agent CLIs are installed, with versions (cached for a short while; off the window's
/// thread because it may start each program once).
#[tauri::command]
async fn detect_harnesses(
    state: State<'_, AppState>,
    fresh: Option<bool>,
    workspace_root: Option<String>,
) -> Result<Vec<prism_core::HarnessInfo>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let config = state
            .resolve_root(workspace_root)
            .ok()
            .and_then(|root| PrismConfig::load_from_file(root.join("prism.config.toml")).ok());
        Ok(prism_core::detect_harnesses_for(
            fresh.unwrap_or(false),
            &|name| config.as_ref().and_then(|c| c.harness_binary_path(name)),
        ))
    })
    .await
}

/// What code navigation can use on this computer: ripgrep, universal-ctags (bundled, downloaded,
/// set in `[nav]` or on `PATH`) and the language servers that were found (only reported). Starts
/// each baseline tool once. `rg_path` and `ctags_path` are the person's `[nav]` settings as typed.
#[tauri::command]
async fn detect_nav_tools(
    rg_path: Option<String>,
    ctags_path: Option<String>,
) -> Result<Vec<prism_core::nav::NavTool>, String> {
    let cfg = prism_core::nav::NavConfig {
        rg_path,
        ctags_path,
        ..Default::default()
    };
    blocking(move || Ok(prism_core::nav::detect_nav_tools(&cfg))).await
}

/// Downloads the pinned build of ripgrep or universal-ctags into PRISM's own tools folder
/// (checked against its SHA-256; no administrator rights). The window asks the person first;
/// nothing else calls this.
#[tauri::command]
async fn download_nav_tool(id: String) -> Result<String, String> {
    if !matches!(id.as_str(), "rg" | "ctags") {
        return Err(format!("PRISM does not download `{id}`."));
    }
    blocking(move || prism_core::nav::download_nav_tool(&id)).await
}

/// The model picker's list: one entry per model, sorted. `typed` are ids the person entered by
/// hand. The arguments are those of `list_available_models`.
#[tauri::command]
async fn list_model_entries(
    state: State<'_, AppState>,
    refresh: bool,
    harness_override: Option<String>,
    workspace_root: Option<String>,
    cache_only: Option<bool>,
    typed: Option<Vec<String>>,
) -> Result<Vec<prism_core::ModelEntry>, String> {
    let state = state.inner().clone();
    blocking(move || {
        let root = state.resolve_root(workspace_root)?;
        let catalog = if cache_only.unwrap_or(false) {
            cached_workspace_models(&root, harness_override.as_deref())?
        } else {
            list_workspace_models_for_harness(&root, refresh, harness_override.as_deref())?
        };
        Ok(prism_core::build_model_entries(
            &catalog.harness,
            &catalog,
            &typed.unwrap_or_default(),
        ))
    })
    .await
}

/// Size, place and show the main window when the app starts.
fn place_main_window(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let prefs = window_prefs_path(app)
        .map(|p| load_window_prefs(&p))
        .unwrap_or_default();
    let area = |m: &tauri::Monitor| {
        let scale = m.scale_factor().max(0.1);
        ScreenArea {
            x: (m.position().x as f64 / scale).round() as i32,
            y: (m.position().y as f64 / scale).round() as i32,
            width: (m.size().width as f64 / scale).round() as u32,
            height: (m.size().height as f64 / scale).round() as u32,
        }
    };
    let monitors = window.available_monitors().unwrap_or_default();
    let primary_name = window
        .primary_monitor()
        .ok()
        .flatten()
        .and_then(|m| m.name().cloned());
    let primary = monitors
        .iter()
        .position(|m| m.name().cloned() == primary_name)
        .unwrap_or(0);
    let areas: Vec<ScreenArea> = monitors.iter().map(area).collect();
    let placement = initial_window_placement(&prefs, &areas, primary);
    let _ = window.set_size(tauri::LogicalSize::new(
        placement.width as f64,
        placement.height as f64,
    ));
    let _ = window.set_position(tauri::LogicalPosition::new(
        placement.x as f64,
        placement.y as f64,
    ));
    if placement.maximized {
        let _ = window.maximize();
    }
    let _ = window.show();
}

/// Remember where the window is as it closes.
fn remember_window_geometry(window: &tauri::Window) {
    let app = window.app_handle();
    let Ok(path) = window_prefs_path(app) else {
        return;
    };
    let mut prefs = load_window_prefs(&path);
    if !prefs.remember_geometry {
        return;
    }
    let scale = window.scale_factor().unwrap_or(1.0).max(0.1);
    let maximized = window.is_maximized().unwrap_or(false);
    let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else {
        return;
    };
    // A maximised window keeps the last normal geometry for the next non-maximised start.
    let normal = match (maximized, prefs.last) {
        (true, Some(previous)) => previous,
        _ => SavedGeometry {
            x: (position.x as f64 / scale).round() as i32,
            y: (position.y as f64 / scale).round() as i32,
            width: (size.width as f64 / scale).round() as u32,
            height: (size.height as f64 / scale).round() as u32,
            maximized: false,
        },
    };
    prefs.last = Some(SavedGeometry {
        maximized,
        ..normal
    });
    let _ = save_window_prefs(&path, &prefs);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Runs live inside this process: `prism stop` must never signal the app.
    prism_core::run_control::mark_embedded_host();
    let root = resolve_workspace_root();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new(root))
        .invoke_handler(tauri::generate_handler![
            attention_alert,
            list_addons,
            approve_addon,
            get_gate_brief,
            get_ticket_evidence,
            load_dag_workspace,
            inspect_folder,
            default_projects_folder,
            validate_repo_url,
            clone_repository,
            list_scopes,
            get_scope,
            scope_tree,
            suggest_scope,
            save_scope,
            set_scope_enabled,
            remove_scope,
            check_scope,
            repo_scope_need,
            cancel_clone,
            gh_status,
            list_github_repos,
            list_workspaces,
            open_workspace,
            get_recent_projects,
            forget_recent_project,
            list_your_projects,
            reopen_last_project,
            detect_harnesses,
            detect_nav_tools,
            download_nav_tool,
            check_computer,
            save_wizard_draft,
            load_wizard_draft,
            clear_wizard_draft,
            list_model_entries,
            create_project_workspace,
            generate_project_plan,
            cancel_project_plan,
            save_wizard_plan,
            load_wizard_plan,
            plan_project_increment,
            cancel_project_increment,
            apply_project_increment,
            apply_plan_decisions,
            suggest_rewrites,
            get_budget,
            detect_extras,
            set_run_cap,
            approve_budget_proposal,
            raise_run_cap,
            decide_budget_request,
            set_budget_enabled,
            get_pricing,
            set_pricing_source,
            set_price_override,
            get_cost_projection,
            load_full_config,
            save_full_config,
            list_agent_specs,
            save_agent_spec,
            list_workspace_files,
            read_workspace_file,
            read_workspace_image,
            write_workspace_file,
            get_git_status_and_diff,
            override_ticket_model,
            list_available_models,
            check_model_endpoint,
            queue_ticket_feedback,
            set_launch_mode,
            launch_workspace_app,
            start_execution_run,
            pause_execution_run,
            stop_execution_run,
            get_run_control_status,
            resolve_escalation,
            resolve_milestone,
            assign_ticket,
            submit_ticket,
            decide_ticket_gate,
            list_prompt_files,
            get_effective_permissions,
            allow_agent_command,
            set_agent_permission_mode,
            preview_agent_permissions,
            read_prompt_file,
            save_prompt_file,
            restore_prompt_files,
            list_workflows,
            apply_workflow,
            save_workflow,
            export_workflow,
            import_workflow,
            check_prerequisites,
            get_window_prefs,
            set_window_prefs,
            post_board_comment,
            override_decision,
            get_workspace_activity,
            get_run_state,
            dispatch_planning_chat,
            scan_import_folder,
            update_standup_review_config,
            generate_standup_review
        ])
        .setup(|app| {
            place_main_window(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                remember_window_geometry(window);
            }
            // Closing the last window ends the app: stop the agents before the process goes.
            if matches!(event, tauri::WindowEvent::Destroyed)
                && window.app_handle().webview_windows().len() <= 1
            {
                shutdown_agents();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building PRISM Tauri application")
        .run(|_app, event| {
            if matches!(
                event,
                tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
            ) {
                // No agent outlives the app.
                shutdown_agents();
            }
        });
}

#[cfg(test)]
mod tests {

    fn inspect_dir(name: &str) -> PathBuf {
        temp_workspace(name)
    }

    #[test]
    fn inspect_folder_reports_an_empty_folder() {
        let ws = inspect_dir("inspect-empty");
        let r = inspect_folder_at(&ws);
        assert!(r.exists && r.empty && r.writable);
        assert!(!r.is_git_repo && !r.is_prism_project && r.problem.is_none());
    }

    #[test]
    fn inspect_folder_sees_git_without_prism() {
        let ws = inspect_dir("inspect-git");
        std::fs::create_dir_all(ws.join(".git")).unwrap();
        let r = inspect_folder_at(&ws);
        assert!(r.is_git_repo && !r.is_prism_project && !r.empty);
        assert!(r.prism_summary.is_none());
    }

    #[test]
    fn inspect_folder_summarises_a_prism_project() {
        let ws = inspect_dir("inspect-prism");
        std::fs::create_dir_all(ws.join(".prism")).unwrap();
        std::fs::write(
            ws.join(".prism").join("tickets-dag.json"),
            r#"{"project_id":"folio","project_name":"Folio","architectural_layers":["Core","UI"],"output_layers":["UI"],"tickets":[]}"#,
        )
        .unwrap();
        let r = inspect_folder_at(&ws);
        assert!(r.is_prism_project);
        let sum = r.prism_summary.expect("summary");
        assert_eq!(sum.name, "Folio");
        assert_eq!((sum.tickets_total, sum.tickets_done), (0, 0));
    }

    #[test]
    fn inspect_folder_refuses_a_newer_format_and_opening_writes_nothing() {
        let ws = inspect_dir("inspect-newer");
        std::fs::create_dir_all(ws.join(".prism")).unwrap();
        std::fs::write(ws.join("prism.config.toml"), "").unwrap();
        std::fs::write(
            ws.join(".prism").join("tickets-dag.json"),
            r#"{"prism_format":99,"project_id":"f","project_name":"F","architectural_layers":["Core"],"output_layers":["Core"],"tickets":[]}"#,
        )
        .unwrap();
        let r = inspect_folder_at(&ws);
        assert!(r.is_prism_project && r.prism_summary.is_none());
        assert_eq!(
            r.format_problem.as_deref(),
            Some("This project was made by a newer PRISM (format 99). Update PRISM to open it.")
        );
        assert!(load_or_init_workspace_run_state(&ws).is_err());
        assert!(!ws.join(".prism").join("prompts").exists());
        assert!(!ws.join(".prism").join("state").exists());
    }

    #[cfg(unix)]
    #[test]
    fn inspect_folder_flags_an_unwritable_folder() {
        use std::os::unix::fs::PermissionsExt;
        let ws = inspect_dir("inspect-ro");
        std::fs::set_permissions(&ws, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = inspect_folder_at(&ws);
        std::fs::set_permissions(&ws, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.exists && !r.writable);
        assert!(r.problem.is_some());
    }

    #[test]
    fn inspect_folder_reports_a_missing_folder() {
        let ws = inspect_dir("inspect-missing");
        let r = inspect_folder_at(&ws.join("not-here"));
        assert!(!r.exists && !r.is_prism_project);
        assert!(r.writable, "it can be created under a writable folder");
    }
    use super::*;
    use prism_core::{ModelAssignment, ReleaseMilestone, Ticket, TransitionPolicy};
    use std::time::SystemTime;

    /// Looking at a folder is reading: everything the window asks for when a folder with no PRISM
    /// project is opened leaves the folder exactly as it was.
    #[test]
    fn opening_a_folder_without_a_project_writes_nothing() {
        let ws = temp_workspace("open-empty");
        std::fs::write(ws.join("main.py"), "print('hi')\n").unwrap();
        let before: Vec<_> = std::fs::read_dir(&ws)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();

        assert!(build_workspace_snapshot(&ws, None, LaunchMode::Stable, Vec::new()).is_err());
        let _ = load_full_prism_config(&ws);
        let _ = read_agent_spec_files(&ws);
        let _ = collect_workspace_files(&ws);
        let _ = collect_workspace_activity(&ws);
        let _ = load_or_init_workspace_run_state(&ws);
        let listed = list_workspace_prompt_files(&ws);
        assert!(
            !listed.is_empty(),
            "the prompt files are still listed (as missing), just not written"
        );
        let _ = read_workspace_prompt_file(&ws, ".prism/prompts/README.md");
        // The model list shows from the configured models, without discovery or a cache file.
        let models = list_workspace_models(&ws, false).unwrap();
        assert!(!models.from_cache && !models.verified);

        let after: Vec<_> = std::fs::read_dir(&ws)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(before.len(), after.len(), "{after:?}");
        assert!(!ws.join(".prism").exists(), "no .prism folder was created");
        assert!(!ws.join("prism.config.toml").exists());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn permission_preview_counts_project_commands_and_allow_everything_has_no_list() {
        let dag: TicketDag = serde_json::from_value(serde_json::json!({
            "project_id": "p", "project_name": "P", "architectural_layers": ["Core"],
            "output_layers": ["Core"], "tickets": [], "milestones": [],
            "setup_commands": ["npm ci"]
        }))
        .unwrap();
        let gate = vec![
            "cargo test --quiet".to_string(),
            "npm run test:e2e".to_string(),
        ];
        let preview = preview_permissions(&dag, &gate, false, "claude", TestStrategy::E2eOnly);
        assert_eq!(preview.mode, "project_commands");
        // npm ci, cargo test, npm run test:e2e + nine git reads + the cargo and npm toolchains.
        assert!(preview.project_commands >= 3 + 9, "{preview:?}");
        let open = preview_permissions(&dag, &gate, true, "claude", TestStrategy::E2eOnly);
        assert_eq!(open.mode, "allow_everything");
        assert_eq!(open.project_commands, 0);

        // No project yet: the starter's list, and nothing is written.
        let ws = temp_workspace("perm-empty");
        let eff = workspace_effective_permissions(&ws).unwrap();
        assert_eq!(eff.mode.as_str(), "project_commands");
        assert!(eff.entries.iter().any(|e| e.command == "git status"));
        assert!(!ws.join(".prism").exists());
        let _ = std::fs::remove_dir_all(&ws);
    }

    fn usage_event_line(ts: u64, ticket: &str) -> String {
        let event = RunEvent {
            config: None,
            timestamp_epoch_secs: ts,
            ticket_id: Some(ticket.into()),
            milestone_id: None,
            event_type: "usage".into(),
            state: Some("implement".into()),
            model: None,
            command: None,
            exit_code: None,
            tokens: None,
            usage: Some(TokenUsage::default()),
            session: None,
            estimated: false,
            agent: None,
            message: "usage".into(),
        };
        serde_json::to_string(&event).unwrap()
    }

    #[test]
    fn event_tail_reads_only_new_lines_and_survives_truncation() {
        use std::io::Write;
        let ws = temp_workspace("event-tail");
        let log = events_log_path(&ws);
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();

        // No log yet.
        assert!(read_usage_events(&ws).is_empty());

        std::fs::write(&log, format!("{}\n", usage_event_line(10, "T1"))).unwrap();
        assert_eq!(read_usage_events(&ws).len(), 1);
        // Nothing new: same answer, and the offset does not move.
        assert_eq!(read_usage_events(&ws).len(), 1);

        // A line the runner is still writing (no newline yet) waits for its newline.
        let partial = usage_event_line(20, "T2");
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        f.write_all(partial.as_bytes()).unwrap();
        f.flush().unwrap();
        assert_eq!(read_usage_events(&ws).len(), 1);
        f.write_all(b"\n").unwrap();
        f.flush().unwrap();
        let rows = read_usage_events(&ws);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].subject, "T2");

        // Only the new bytes are parsed: garbage already consumed is never looked at again, and
        // an unparsable line is skipped.
        f.write_all(b"not json\n").unwrap();
        f.write_all(format!("{}\n", usage_event_line(30, "T3")).as_bytes())
            .unwrap();
        drop(f);
        assert_eq!(read_usage_events(&ws).len(), 3);

        // Truncated and rewritten shorter: read again from the start.
        std::fs::write(&log, format!("{}\n", usage_event_line(99, "T9"))).unwrap();
        let rows = read_usage_events(&ws);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].subject, "T9");

        // Replaced by a longer file with different content: also read again.
        let replaced: String = (0..5)
            .map(|i| format!("{}\n", usage_event_line(200 + i, "R")))
            .collect();
        std::fs::write(&log, replaced).unwrap();
        assert_eq!(read_usage_events(&ws).len(), 5);

        // Removed: nothing.
        std::fs::remove_file(&log).unwrap();
        assert!(read_usage_events(&ws).is_empty());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_run_is_starting_only_until_the_runner_holds_the_lock() {
        let ws = temp_workspace("starting");
        assert!(!run_is_starting(&ws));
        let guard = StartingGuard::claim(&ws).expect("first claim");
        assert!(run_is_starting(&ws));
        // A second claim fails and must not clear the first one's mark.
        assert!(StartingGuard::claim(&ws).is_none());
        assert!(run_is_starting(&ws));
        drop(guard);
        assert!(!run_is_starting(&ws));
        // Free again afterwards.
        assert!(StartingGuard::claim(&ws).is_some());
        assert!(!run_is_starting(&ws));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn mutation_locks_are_per_workspace_and_shared() {
        let state = AppState::new(PathBuf::from("/tmp/a"));
        let a1 = state.mutation_lock(Path::new("/tmp/a"));
        let a2 = state.mutation_lock(Path::new("/tmp/a"));
        let b = state.mutation_lock(Path::new("/tmp/b"));
        assert!(Arc::ptr_eq(&a1, &a2));
        assert!(!Arc::ptr_eq(&a1, &b));
        // Two workers counting under the lock never interleave their read and write.
        let counter = Arc::new(Mutex::new(0u32));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let lock = state.mutation_lock(Path::new("/tmp/a"));
                let counter = counter.clone();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        let _g = lock.lock().unwrap();
                        let read = *counter.lock().unwrap();
                        std::thread::yield_now();
                        *counter.lock().unwrap() = read + 1;
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(*counter.lock().unwrap(), 400);
    }

    #[test]
    fn concurrent_starts_yield_exactly_one_claim() {
        let ws = temp_workspace("double-start");
        let winners: Vec<_> = (0..16)
            .map(|_| {
                let ws = ws.clone();
                std::thread::spawn(move || StartingGuard::claim(&ws))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        assert_eq!(winners.iter().filter(|g| g.is_some()).count(), 1);

        drop(winners);
        assert!(!run_is_starting(&ws));
        let _ = std::fs::remove_dir_all(&ws);
    }

    fn temp_workspace(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = crate::test_tmp::registered(format!(
            "prism-desktop-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_sample_folio_dag_and_computes_waves() {
        let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace parent")
            .to_path_buf();

        let snapshot = build_workspace_snapshot(&workspace_root, None, LaunchMode::Stable, vec![])
            .expect("snapshot loads");

        assert_eq!(snapshot.dag.project_id, "folio");
        assert_eq!(snapshot.waves.len(), 5);
        assert_eq!(snapshot.waves[0], vec!["T01"]);
        assert_eq!(snapshot.waves[2], vec!["T03", "T04", "T05"]);
        assert_eq!(snapshot.ready_ticket_ids, vec!["T05"]);
        assert_eq!(
            snapshot.active_stable_tag.as_deref(),
            Some("prism-stable-v0.1.0")
        );
        assert_eq!(snapshot.config.chrome_budget_px, 122);
    }

    #[test]
    fn overrides_ticket_model_in_temp_workspace() {
        let temp_dir = temp_workspace("override");
        let prism_dir = temp_dir.join(".prism");
        std::fs::create_dir_all(&prism_dir).unwrap();

        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        std::fs::copy(
            repo_root.join(".prism").join("tickets-dag.json"),
            prism_dir.join("tickets-dag.json"),
        )
        .unwrap();

        let updated = apply_model_override(&temp_dir, "T05", "claude-sonnet-5-5", None).unwrap();
        let t05 = updated.tickets.iter().find(|t| t.id == "T05").unwrap();
        assert_eq!(t05.model_assignment.model, "claude-sonnet-5-5");
        assert!(t05.model_assignment.user_override);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn updates_standup_review_config_in_prism_config_toml() {
        let temp_dir = temp_workspace("standup-cfg");
        let prism_dir = temp_dir.join(".prism");
        std::fs::create_dir_all(&prism_dir).unwrap();

        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        std::fs::copy(
            repo_root.join("prism.config.toml"),
            temp_dir.join("prism.config.toml"),
        )
        .unwrap();
        std::fs::copy(
            repo_root.join(".prism").join("tickets-dag.json"),
            prism_dir.join("tickets-dag.json"),
        )
        .unwrap();

        let next = StandupReviewConfig {
            enabled: true,
            tts_engine: "mock".into(),
            tts_voice: "af_bella".into(),
            output_dir: ".prism/reviews".into(),
            require_all_milestone_slices: true,
        };
        apply_standup_review_config(&temp_dir, next.clone()).unwrap();

        let snapshot = build_workspace_snapshot(&temp_dir, None, LaunchMode::Stable, vec![])
            .expect("snapshot reloads");
        assert_eq!(snapshot.config.standup_review, next);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn full_prism_config_round_trip_persistence() {
        let temp_dir = temp_workspace("full-config");
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        std::fs::copy(
            repo_root.join("prism.config.toml"),
            temp_dir.join("prism.config.toml"),
        )
        .unwrap();

        let mut cfg = load_full_prism_config(&temp_dir).unwrap();
        cfg.harness.active = "claude".into();
        cfg.harness.skills = vec!["prism-orchestrator-cli".into(), "grill-me".into()];
        cfg.harness.mcp_servers = vec!["filesystem".into(), "git-audit".into()];
        cfg.context_limits.insert("claude-opus".into(), 180_000);
        cfg.state_machines.planning.policy = TransitionPolicy::NextPreviousOnly;
        cfg.state_machines.implementation.policy = TransitionPolicy::ToAny;
        cfg.standup_review = Some(StandupReviewConfig {
            enabled: true,
            tts_engine: "mock".into(),
            tts_voice: "af_nova".into(),
            output_dir: ".prism/reviews-test".into(),
            require_all_milestone_slices: false,
        });

        save_full_prism_config(&temp_dir, &cfg).unwrap();
        let reloaded = load_full_prism_config(&temp_dir).unwrap();

        assert_eq!(reloaded.harness.active, "claude");
        assert_eq!(
            reloaded.harness.skills,
            vec!["prism-orchestrator-cli", "grill-me"]
        );
        assert_eq!(
            reloaded.harness.mcp_servers,
            vec!["filesystem", "git-audit"]
        );
        assert_eq!(reloaded.context_limits.get("claude-opus"), Some(&180_000));
        assert_eq!(
            reloaded.state_machines.planning.policy,
            TransitionPolicy::NextPreviousOnly
        );
        assert_eq!(
            reloaded.state_machines.implementation.policy,
            TransitionPolicy::ToAny
        );
        let standup = reloaded.standup_review.expect("standup preserved");
        assert!(standup.enabled);
        assert_eq!(standup.tts_voice, "af_nova");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn reads_and_writes_agent_specs_and_blocks_traversal() {
        let temp_dir = temp_workspace("agents");
        let agents_dir = temp_dir.join(".prism").join("agents");
        std::fs::create_dir_all(&agents_dir).unwrap();
        std::fs::write(
            agents_dir.join("implementer.md"),
            "# Implementer\nInitial.\n",
        )
        .unwrap();

        let specs = read_agent_spec_files(&temp_dir).unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].relative_path, ".prism/agents/implementer.md");

        let updated = write_agent_spec_file(
            &temp_dir,
            ".prism/agents/implementer.md",
            "# Implementer\nUpdated spec.\n",
        )
        .unwrap();
        assert!(updated.content.contains("Updated spec."));

        // Reject path traversal outside .prism/agents
        let err = write_agent_spec_file(&temp_dir, "../escape.md", "# Bad").unwrap_err();
        assert!(err.contains("traversal") || err.contains(".prism/agents/"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    fn make_req(root: &Path, id: &str, name: &str, harness: &str) -> CreateProjectRequest {
        CreateProjectRequest {
            workspace_root: root.display().to_string(),
            project_id: id.into(),
            project_name: name.into(),
            harness: harness.into(),
            planning_model: "claude-opus".into(),
            execution_model: None,
            skills: vec!["prism-orchestrator-cli".into(), "grill-me".into()],
            mcp_servers: vec!["filesystem".into()],
            generic_prompt_due_diligence: true,
            prd_markdown: format!("# PRD — {name}\n\nInitial specification.\n"),
            qa_required_commands: None,
            launch_config: None,
            test_strategy: TestStrategy::default(),
            run_without_asking: false,
            e2e_vision_model: None,
            advisor_model: None,
            workflow: None,
            workflow_params: BTreeMap::new(),
            planning_calls: Vec::new(),
            budget: None,
            run_cap_usd: None,
            spec_record: None,
            import: false,
            import_paths: Vec::new(),
            import_scope: None,
            dag: TicketDag {
                project_id: id.into(),
                project_name: name.into(),
                project_summary: String::new(),
                domain_profile: Some("ui_ux_app".into()),
                architectural_layers: vec!["Core".into(), "UI".into()],
                output_layers: vec!["UI".into()],
                tickets: vec![Ticket {
                    flow: None,
                    domain: None,
                    prompt_flags: Vec::new(),
                    scope: None,
                    id: "S01".into(),
                    title: format!("{name} bootstrap slice"),
                    description: "End-to-end vertical slice".into(),
                    status: TicketStatus::InProgress,
                    depends_on: vec![],
                    layers_impacted: vec!["Core".into(), "UI".into()],
                    implementation_state: "make_it_green".into(),
                    model_assignment: ModelAssignment {
                        model: "claude-haiku".into(),
                        rationale: "Smallest-model-first".into(),
                        user_override: false,
                        context_tokens: 18_000,
                    },
                    worktree_branch: None,
                    milestone_id: Some("m1".into()),
                    assignee: Default::default(),
                    acceptance_criteria: Vec::new(),
                    owned_paths: Vec::new(),
                    gate_commands: Vec::new(),
                    requires: Vec::new(),
                    kind: Default::default(),
                    integrates: Vec::new(),
                }],
                milestones: vec![ReleaseMilestone {
                    scope: None,
                    id: "m1".into(),
                    version: "v0.1.0".into(),
                    label: "MVP".into(),
                    required_tickets: vec!["S01".into()],
                    vision_e2e_passed: false,
                    stable_git_tag: None,
                    standup_review_artifact: None,
                }],
                conventions: Default::default(),
                prerequisites: Vec::new(),
                ignore_patterns: Vec::new(),
                scaffold: None,
                setup_commands: Vec::new(),
            },
        }
    }

    #[test]
    fn creates_and_summarizes_isolated_multi_project_workspaces() {
        let ws_a = temp_workspace("ws-a");
        let ws_b = temp_workspace("ws-b");

        let snap_a =
            initialize_project_workspace(&make_req(&ws_a, "proj-a", "Alpha App", "opencode"))
                .unwrap();
        let snap_b =
            initialize_project_workspace(&make_req(&ws_b, "proj-b", "Beta CLI", "claude")).unwrap();

        assert_eq!(snap_a.dag.project_id, "proj-a");
        assert_eq!(snap_b.dag.project_id, "proj-b");
        assert_eq!(snap_a.config.active_harness, "opencode");
        assert_eq!(snap_b.config.active_harness, "claude");

        let sum_a = summarize_workspace(&ws_a, true).unwrap();
        let sum_b = summarize_workspace(&ws_b, false).unwrap();
        // A new project always starts queued in the machine's first state, whatever the request held.
        assert_eq!(sum_a.active_phase, "Planning");
        assert_eq!(snap_a.dag.tickets[0].status, TicketStatus::Queued);
        assert_eq!(snap_a.dag.tickets[0].implementation_state, "implement");
        assert_eq!(sum_a.total_tickets, 1);
        assert!(sum_a.is_active);
        assert!(!sum_b.is_active);
        assert_eq!(sum_b.active_harness, "claude");

        let _ = std::fs::remove_dir_all(&ws_a);
        let _ = std::fs::remove_dir_all(&ws_b);
    }

    #[test]
    fn reads_workspace_files_and_collects_git_diff_and_tags() {
        let temp_dir = temp_workspace("git-diff");

        let run_git = |args: &[&str]| {
            let status = prism_core::process_util::command("git")
                .args(args)
                .current_dir(&temp_dir)
                .status()
                .expect("git command runs");
            assert!(status.success(), "git {:?} failed", args);
        };

        run_git(&["init"]);
        run_git(&["config", "user.email", "prism@example.com"]);
        run_git(&["config", "user.name", "PRISM Test"]);

        std::fs::create_dir_all(temp_dir.join("src")).unwrap();
        std::fs::write(
            temp_dir.join("src/main.rs"),
            "fn main() {\n    println!(\"v1\");\n}\n",
        )
        .unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "initial"]);
        run_git(&["tag", "prism-stable-v0.1.0"]);

        // Modify file to produce a git status entry and unified diff
        std::fs::write(
            temp_dir.join("src/main.rs"),
            "fn main() {\n    println!(\"v2\");\n}\n",
        )
        .unwrap();

        let files = collect_workspace_files(&temp_dir).unwrap();
        assert!(files.iter().any(|f| f.relative_path == "src/main.rs"));

        let file_content = read_workspace_file_safe(&temp_dir, "src/main.rs").unwrap();
        assert_eq!(file_content.language, "rust");
        assert!(file_content.content.contains("v2"));

        // Ensure traversal is blocked
        assert!(read_workspace_file_safe(&temp_dir, "../etc/passwd").is_err());

        let report = collect_git_diff_report(&temp_dir).unwrap();
        assert!(report
            .status_entries
            .iter()
            .any(|e| e.path == "src/main.rs"));
        assert_eq!(report.diff_files.len(), 1);
        assert_eq!(report.diff_files[0].path, "src/main.rs");
        assert!(report.diff_files[0]
            .lines
            .iter()
            .any(|l| l.kind == "removed" && l.content.contains("v1")));
        assert!(report.diff_files[0]
            .lines
            .iter()
            .any(|l| l.kind == "added" && l.content.contains("v2")));
        assert_eq!(report.stable_tags, vec!["prism-stable-v0.1.0".to_string()]);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn enforces_effective_model_policy_in_apply_model_override_and_snapshot() {
        let temp_dir = temp_workspace("model-policy");
        let prism_dir = temp_dir.join(".prism");
        std::fs::create_dir_all(&prism_dir).unwrap();

        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        std::fs::copy(
            repo_root.join("prism.config.toml"),
            temp_dir.join("prism.config.toml"),
        )
        .unwrap();
        std::fs::copy(
            repo_root.join(".prism").join("tickets-dag.json"),
            prism_dir.join("tickets-dag.json"),
        )
        .unwrap();

        // Configure strict allowlist + denylist in prism.config.toml
        let mut cfg = load_full_prism_config(&temp_dir).unwrap();
        // The project chose these; context-limit keys are not choices.
        cfg.planning.default_model = "claude-sonnet-5.5".into();
        let mut models = cfg.models_config();
        models.allowed = vec![
            "claude-sonnet-5.5".into(),
            "inkling-2-mini".into(),
            "claude-haiku".into(),
        ];
        models.denied = vec!["claude-haiku".into()];
        cfg.models = Some(models);
        save_full_prism_config(&temp_dir, &cfg).unwrap();

        // Snapshot exposes only (discovered ∩ allowed) − denied
        let snapshot = build_workspace_snapshot(&temp_dir, None, LaunchMode::Stable, vec![])
            .expect("snapshot loads");
        assert_eq!(
            snapshot.config.available_models,
            vec![
                "claude-sonnet-5.5".to_string(),
                "inkling-2-mini".to_string()
            ]
        );
        assert_eq!(
            snapshot
                .config
                .model_aliases
                .get("fast")
                .map(String::as_str),
            Some("inkling-2-mini")
        );

        // Denied model rejected with clear error
        let denied_err = apply_model_override(&temp_dir, "T05", "claude-haiku", None).unwrap_err();
        assert!(
            denied_err.contains("denied") || denied_err.contains("rejected"),
            "unexpected error: {denied_err}"
        );

        // Out-of-allowlist model rejected
        let not_allowed_err =
            apply_model_override(&temp_dir, "T05", "claude-opus", None).unwrap_err();
        assert!(
            not_allowed_err.contains("not permitted") || not_allowed_err.contains("rejected"),
            "unexpected error: {not_allowed_err}"
        );

        // Logical tier alias ("fast") resolves cleanly to allowed endpoint model ("inkling-2-mini")
        let updated = apply_model_override(&temp_dir, "T05", "fast", None).unwrap();
        let t05 = updated.tickets.iter().find(|t| t.id == "T05").unwrap();
        assert_eq!(t05.model_assignment.model, "inkling-2-mini");
        assert!(t05.model_assignment.user_override);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

#[cfg(test)]
mod phase3_tests {
    use super::*;
    use prism_core::{
        append_board_entry, shutdown_requested, BoardKind, ModelAssignment, ReleaseMilestone,
        RunLock, StateRole, Ticket,
    };

    fn temp_workspace(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = crate::test_tmp::registered(format!(
            "prism-desktop-p3-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ticket(id: &str, status: TicketStatus) -> Ticket {
        Ticket {
            flow: None,
            domain: None,
            prompt_flags: Vec::new(),
            scope: None,
            id: id.into(),
            title: format!("Slice {id}"),
            description: "A slice".into(),
            status,
            depends_on: vec![],
            layers_impacted: vec!["Core".into(), "UI".into()],
            implementation_state: "make_it_red".into(),
            model_assignment: ModelAssignment {
                model: "small-model".into(),
                rationale: "fast".into(),
                user_override: false,
                context_tokens: 0,
            },
            worktree_branch: None,
            milestone_id: Some("m1".into()),
            assignee: Default::default(),
            acceptance_criteria: vec!["It works".into()],
            owned_paths: vec![format!("src/{id}")],
            gate_commands: Vec::new(),
            requires: Vec::new(),
            kind: Default::default(),
            integrates: Vec::new(),
        }
    }

    fn request(root: &Path, harness: &str) -> CreateProjectRequest {
        CreateProjectRequest {
            workspace_root: root.display().to_string(),
            project_id: "p3".into(),
            project_name: "Phase 3".into(),
            harness: harness.into(),
            planning_model: "big-model".into(),
            execution_model: Some("small-model".into()),
            skills: vec![],
            mcp_servers: vec![],
            generic_prompt_due_diligence: true,
            prd_markdown: "# Spec\n".into(),
            qa_required_commands: Some(vec!["run-checks".into(), "run-e2e".into()]),
            launch_config: None,
            test_strategy: TestStrategy::E2eOnly,
            run_without_asking: true,
            e2e_vision_model: None,
            advisor_model: None,
            workflow: None,
            workflow_params: BTreeMap::new(),
            planning_calls: vec![PlanningCall {
                label: "outline".into(),
                model: "big-model".into(),
                usage: TokenUsage {
                    input_tokens: 900,
                    output_tokens: 100,
                    dispatches: 1,
                    ..TokenUsage::default()
                },
            }],
            budget: None,
            run_cap_usd: None,
            spec_record: None,
            import: false,
            import_paths: Vec::new(),
            import_scope: None,
            dag: TicketDag {
                project_id: "p3".into(),
                project_name: "Phase 3".into(),
                project_summary: String::new(),
                domain_profile: Some("cli_script".into()),
                architectural_layers: vec!["Core".into(), "UI".into()],
                output_layers: vec!["UI".into()],
                tickets: vec![
                    ticket("T01", TicketStatus::Verified),
                    ticket("T02", TicketStatus::InProgress),
                ],
                milestones: vec![ReleaseMilestone {
                    scope: None,
                    id: "m1".into(),
                    version: "v0.1.0".into(),
                    label: "MVP".into(),
                    required_tickets: vec!["T01".into(), "T02".into()],
                    vision_e2e_passed: false,
                    stable_git_tag: None,
                    standup_review_artifact: None,
                }],
                conventions: Default::default(),
                prerequisites: Vec::new(),
                ignore_patterns: Vec::new(),
                scaffold: None,
                setup_commands: Vec::new(),
            },
        }
    }

    #[test]
    fn default_config_names_no_models_and_a_new_project_ignores_the_open_one() {
        let limits = default_context_limits();
        assert_eq!(limits.len(), 1);
        assert!(limits.contains_key("default"));

        let template = temp_workspace("tmpl-cfg");
        let ws = temp_workspace("create-neutral");
        std::fs::write(
            template.join("prism.config.toml"),
            "[models.endpoints.local-qwen]\nmodel = \"qwen-x\"\nbase_url = \"http://127.0.0.1:1/v1\"\n\n[models.aliases]\nfast = \"gemini-neon\"\n\n[context_limits]\ndefault = 5\ngemini-neon = 7\n",
        )
        .unwrap();
        initialize_project_workspace_with_template(&request(&ws, "claude"), Some(&template))
            .unwrap();
        let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
        let text = std::fs::read_to_string(ws.join("prism.config.toml")).unwrap();
        assert!(
            !text.contains("gemini") && !text.contains("local-qwen"),
            "{text}"
        );
        assert!(cfg.models_config().endpoints.is_empty());
        let keys: Vec<_> = cfg.context_limits.keys().cloned().collect();
        assert_eq!(keys, vec!["default".to_string()]);
        // The fallback model list is only what the project chose.
        let pool = cfg.configured_fallback_models();
        assert!(
            pool.iter()
                .all(|m| m.starts_with("claude-") || m == "big-model" || m == "small-model"),
            "{pool:?}"
        );
    }

    #[test]
    fn project_creation_writes_an_unattended_ready_workspace() {
        let template = temp_workspace("template");
        let ws = temp_workspace("create");
        // A template workspace with an outdated milestone verifier and a custom extra spec.
        std::fs::create_dir_all(template.join(".prism/agents")).unwrap();
        std::fs::write(
            template.join(".prism/agents/vision-e2e.md"),
            "# Old\nregress to make_it_green; 120 px chrome budget\n",
        )
        .unwrap();
        std::fs::write(template.join(".prism/agents/my-extra.md"), "# Extra\n").unwrap();

        let snapshot =
            initialize_project_workspace_with_template(&request(&ws, "claude"), Some(&template))
                .unwrap();
        // A new project is one commit holding everything, the budget files included.
        let git = |args: &[&str]| {
            let out = prism_core::process_util::command("git")
                .args(args)
                .current_dir(&ws)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert_eq!(git(&["rev-list", "--count", "HEAD"]), "1");
        assert!(git(&["log", "-1", "--pretty=%s"]).contains("create project"));
        assert!(git(&["ls-files", ".prism"]).contains(".prism/budget"));
        assert_eq!(git(&["status", "--porcelain"]), "");
        // Never the request's states or statuses: always queued in the machine's first state.
        assert!(snapshot
            .dag
            .tickets
            .iter()
            .all(|t| t.status == TicketStatus::Queued && t.implementation_state == "implement"));

        let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
        assert_eq!(cfg.harness.active, "claude");
        assert_eq!(
            cfg.permissions_config().mode,
            prism_core::permissions::PermissionMode::AllowEverything
        );
        assert_eq!(cfg.planning.test_strategy, TestStrategy::E2eOnly);
        let states = &cfg.state_machines.implementation.states;
        assert_eq!(states[0].id, "implement");
        let qa = states.iter().find(|s| s.has_role(StateRole::Qa)).unwrap();
        assert_eq!(qa.model.as_deref(), Some("planning"));
        assert_eq!(qa.required_commands, vec!["run-checks", "run-e2e"]);
        let aliases = cfg.models_config().aliases;
        assert_eq!(
            aliases.get("planning").map(String::as_str),
            Some("big-model")
        );
        assert_eq!(aliases.get("fast").map(String::as_str), Some("small-model"));
        assert_eq!(
            aliases.get("e2e_vision").map(String::as_str),
            Some("big-model")
        );
        assert!(cfg.runner.is_some());
        cfg.validate(&ws).expect("agent specs are in place");

        let verifier = std::fs::read_to_string(ws.join(".prism/agents/vision-e2e.md")).unwrap();
        assert!(verifier.contains("release verifier"), "{verifier}");
        assert!(!verifier.contains("make_it_green") && !verifier.contains("120"));
        assert!(ws.join(".prism/agents/e2e-implementer.md").is_file());
        assert!(ws.join(".prism/agents/my-extra.md").is_file());

        // The planner's tokens are in the new workspace's usage.
        let activity = collect_workspace_activity(&ws);
        assert_eq!(activity.usage_by_role["planner"].total_tokens(), 1000);
        assert_eq!(activity.usage_by_model["big-model"].dispatches, 1);

        // `acceptEdits` when the user did not allow unattended commands; tdd starts in its first state.
        let ws2 = temp_workspace("create-tdd");
        let mut req = request(&ws2, "claude");
        req.run_without_asking = false;
        req.test_strategy = TestStrategy::Tdd;
        let snapshot = initialize_project_workspace(&req).unwrap();
        assert!(snapshot
            .dag
            .tickets
            .iter()
            .all(|t| t.implementation_state == "make_it_red"));
        let cfg = PrismConfig::load_from_file(ws2.join("prism.config.toml")).unwrap();
        assert_eq!(
            cfg.permissions_config().mode,
            prism_core::permissions::PermissionMode::ProjectCommands
        );
        for dir in [template, ws, ws2] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn an_imported_folder_keeps_its_files_gains_the_dossier_and_is_not_imported_twice() {
        let ws = temp_workspace("import-create");
        std::fs::write(
            ws.join("package.json"),
            r#"{"name":"x","scripts":{"build":"vite build"}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(ws.join("docs")).unwrap();
        std::fs::write(ws.join("docs/PRD.md"), "# mine\n").unwrap();
        std::fs::write(ws.join(".env"), "TOKEN=abcdefghijklmnop1234\n").unwrap();
        std::fs::write(ws.join(".gitignore"), "node_modules/\n").unwrap();
        let mut req = request(&ws, "claude");
        req.import = true;
        initialize_project_workspace(&req).unwrap();
        assert_eq!(
            std::fs::read_to_string(ws.join("docs/PRD.md")).unwrap(),
            "# mine\n"
        );
        assert!(ws.join("docs/PRISM-SPEC.md").is_file());
        let dossier = std::fs::read_to_string(ws.join(".prism/import/dossier.md")).unwrap();
        assert!(dossier.contains("npm run build") && !dossier.contains("abcdefghijklmnop"));
        let ignore = std::fs::read_to_string(ws.join(".gitignore")).unwrap();
        assert!(ignore.contains("node_modules/") && ignore.contains(".prism/worktrees/"));
        let again = initialize_project_workspace(&req).unwrap_err();
        assert!(again.contains("already a PRISM project"), "{again}");
        let _ = std::fs::remove_dir_all(ws);
    }

    #[test]
    fn a_project_is_created_with_the_workflow_the_wizard_chose() {
        let ws = temp_workspace("workflow-create");
        let mut req = request(&ws, "claude");
        req.qa_required_commands = Some(vec!["run-checks".into()]);
        req.workflow = Some("stripe-minions".into());
        let snapshot = initialize_project_workspace(&req).unwrap();
        let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
        let ids: Vec<&str> = cfg
            .state_machines
            .implementation
            .states
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["implement", "lint", "ci", "fix_ci", "review"]);
        assert_eq!(
            cfg.state_machines.implementation.states[1].required_commands,
            vec!["run-checks"]
        );
        assert!(ws.join(".prism/agents/minions-fix-ci.md").is_file());
        assert_eq!(snapshot.dag.tickets[0].implementation_state, "implement");
        let listing = list_workspace_workflows(Some(&ws));
        assert_eq!(listing.applied.as_deref(), Some("stripe-minions"));
        assert!(!listing.run_active);
        assert!(listing.workflows.iter().any(|w| w.id == "prism-e2e"));
        assert_eq!(listing.default_id, "prism-e2e");

        // An unknown template is refused before anything is written.
        let ws2 = temp_workspace("workflow-create-bad");
        let mut bad = request(&ws2, "claude");
        bad.workflow = Some("nope".into());
        assert!(initialize_project_workspace(&bad)
            .unwrap_err()
            .contains("no workflow `nope`"));
        assert!(!ws2.join("prism.config.toml").exists());
        for dir in [ws, ws2] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn summarize_counts_superseded_tickets_as_done() {
        let ws = temp_workspace("summary");
        initialize_project_workspace(&request(&ws, "claude")).unwrap();
        let dag_path = ws.join(".prism/tickets-dag.json");
        let mut dag = TicketDag::load_from_file(&dag_path).unwrap();
        dag.tickets[0].status = TicketStatus::Superseded;
        dag.tickets[1].status = TicketStatus::Verified;
        dag.save_to_file(&dag_path).unwrap();
        let summary = summarize_workspace(&ws, true).unwrap();
        assert_eq!(summary.verified_tickets, 2);
        assert_eq!(summary.active_phase, "Verified");
        let _ = std::fs::remove_dir_all(ws);
    }

    #[cfg(unix)]
    #[cfg(unix)]
    #[test]
    fn workspace_image_reads_are_contained_typed_and_capped() {
        let base = crate::test_tmp::registered(format!("prism-img-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let ws = base.join("ws");
        let outside = base.join("outside");
        std::fs::create_dir_all(ws.join("docs")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let png: &[u8] = b"\x89PNG\r\n\x1a\n0000";
        std::fs::write(ws.join("docs/ok.png"), png).unwrap();
        std::fs::write(outside.join("secret.png"), png).unwrap();
        std::fs::write(ws.join("docs/notes.txt"), "text").unwrap();
        std::fs::write(ws.join("docs/fake.png"), "<html>not a picture</html>").unwrap();
        std::fs::write(ws.join("docs/vector.svg"), "<svg/>").unwrap();
        std::os::unix::fs::symlink(&outside, ws.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.png"), ws.join("docs/evil.png")).unwrap();
        let big = std::fs::File::create(ws.join("docs/big.png")).unwrap();
        big.set_len(MAX_WORKSPACE_IMAGE_BYTES + 1).unwrap();

        let url = read_workspace_image_safe(&ws, "docs/ok.png").unwrap();
        assert_eq!(url, "data:image/png;base64,iVBORw0KGgowMDAw");
        assert!(read_workspace_image_safe(&ws, "../outside/secret.png").is_err());
        assert!(read_workspace_image_safe(&ws, "/etc/hostname").is_err());
        assert!(read_workspace_image_safe(&ws, "link/secret.png").is_err());
        assert!(read_workspace_image_safe(&ws, "docs/evil.png").is_err());
        assert!(read_workspace_image_safe(&ws, "docs/notes.txt").is_err());
        assert!(read_workspace_image_safe(&ws, "docs/vector.svg").is_err());
        let fake = read_workspace_image_safe(&ws, "docs/fake.png").unwrap_err();
        assert!(fake.contains("not a picture"), "{fake}");
        let err = read_workspace_image_safe(&ws, "docs/big.png").unwrap_err();
        assert!(err.contains("too large"), "{err}");
        assert!(read_workspace_image_safe(&ws, "docs/missing.png").is_err());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn workspace_file_write_keeps_every_byte_of_the_text() {
        let base = temp_workspace("bytes");
        let ws = base.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let samples = [
            "# Title\r\n\r\nLine two\r\n",
            "\u{feff}# With a byte-order mark\n",
            "no final newline",
            "mixed\r\nendings\nand a lone\rreturn\n\n\n",
            "",
        ];
        for (i, text) in samples.iter().enumerate() {
            let path = format!("docs/sample-{i}.md");
            write_workspace_file_safe(&ws, &path, text).unwrap();
            assert_eq!(std::fs::read(ws.join(&path)).unwrap(), text.as_bytes());
            assert_eq!(read_workspace_file_safe(&ws, &path).unwrap().content, *text);
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_commands_refuse_symlink_escapes_and_protected_directories() {
        let base = temp_workspace("paths");
        let ws = base.join("ws");
        let outside = base.join("outside");
        std::fs::create_dir_all(ws.join(".prism/agents")).unwrap();
        std::fs::create_dir_all(ws.join(".prism/state")).unwrap();
        std::fs::create_dir_all(ws.join(".git")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        std::os::unix::fs::symlink(&outside, ws.join("link")).unwrap();
        std::os::unix::fs::symlink(&outside, ws.join(".prism/agents/out")).unwrap();
        std::os::unix::fs::symlink(outside.join("spec.md"), ws.join(".prism/agents/evil.md"))
            .unwrap();

        // Ordinary files work, including ones in new directories.
        let written = write_workspace_file_safe(&ws, "src/new/main.txt", "hello").unwrap();
        assert_eq!(written.relative_path, "src/new/main.txt");
        assert_eq!(
            read_workspace_file_safe(&ws, "src/new/main.txt")
                .unwrap()
                .content,
            "hello"
        );

        // Through a symlink that leaves the workspace: refused for writes and reads.
        let err = write_workspace_file_safe(&ws, "link/pwned.txt", "x").unwrap_err();
        assert!(err.contains("outside the workspace"), "{err}");
        assert!(!outside.join("pwned.txt").exists());
        assert!(read_workspace_file_safe(&ws, "link/secret.txt").is_err());
        assert!(write_workspace_file_safe(&ws, "../outside/pwned.txt", "x").is_err());
        assert!(write_workspace_file_safe(&ws, "/tmp/pwned.txt", "x").is_err());

        // git's data and PRISM's run state are never written by the editor.
        assert!(write_workspace_file_safe(&ws, ".git/config", "x").is_err());
        assert!(write_workspace_file_safe(&ws, ".git/hooks/pre-commit", "x").is_err());
        assert!(write_workspace_file_safe(&ws, ".prism/state/run-state.json", "{}").is_err());
        assert!(!ws.join(".git/config").exists());
        assert!(write_workspace_file_safe(&ws, ".prism/launch.json", "{}").is_ok());

        // Agent specs: same containment check.
        assert!(write_agent_spec_file(&ws, ".prism/agents/ok.md", "# ok").is_ok());
        assert!(write_agent_spec_file(&ws, ".prism/agents/out/spec.md", "# bad").is_err());
        assert!(write_agent_spec_file(&ws, ".prism/agents/evil.md", "# bad").is_err());
        assert!(!outside.join("spec.md").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn start_reports_already_running_without_touching_state() {
        let ws = temp_workspace("already");
        initialize_project_workspace(&request(&ws, "claude")).unwrap();
        let state_path = ws.join(".prism/state/run-state.json");
        let before = std::fs::read(&state_path).unwrap();

        // This test process holds the run lock: a run is active.
        let lock = RunLock::acquire(&ws).unwrap();
        let result = start_workspace_run(&ws, 2, Arc::new(AtomicBool::new(false))).unwrap();
        assert!(!result.started);
        assert!(result.already_running);
        assert_eq!(result.active_pid, Some(std::process::id()));
        assert!(result.message.contains("already running"));
        assert_ne!(result.state.status, RunStatus::Running);
        assert_eq!(
            std::fs::read(&state_path).unwrap(),
            before,
            "state untouched"
        );

        // A failure report is never written over an active run either.
        record_run_failure(&ws, &RunnerError::InvalidMaxParallel);
        record_run_failure(&ws, &RunnerError::AlreadyRunning { pid: 1 });
        assert_eq!(std::fs::read(&state_path).unwrap(), before);

        // Pause, resolve, assign and comments are requests while a run is active.
        let paused = pause_workspace_run(&ws).unwrap();
        assert!(!paused.applied && paused.run_active);
        assert!(paused.message.contains("requested"));
        let assigned = assign_workspace_ticket(&ws, "T01", None).unwrap();
        assert!(!assigned.applied);
        let comment = post_workspace_board_comment(&ws, "T01", "please keep it small").unwrap();
        assert!(!comment.applied);
        let milestone = resolve_workspace_milestone(&ws, "m1", "go on").unwrap();
        assert!(!milestone.applied);
        assert_eq!(std::fs::read(&state_path).unwrap(), before);
        let activity = collect_workspace_activity(&ws);
        assert_eq!(activity.active_run_pid, Some(std::process::id()));
        assert_eq!(activity.pending_requests, 4);
        // Only the plan's approval event (written when the project was created) is on the board.
        assert!(
            activity
                .board
                .iter()
                .all(|e| e.entry.meta_str("outcome") == Some("plan_approved")),
            "the comment waits in the inbox"
        );
        drop(lock);

        // With no run active the same commands apply at once.
        assert!(
            post_workspace_board_comment(&ws, "", "hello everyone")
                .unwrap()
                .applied
        );
        let activity = collect_workspace_activity(&ws);
        // The plan's approval event, then the comment.
        assert_eq!(activity.board.len(), 2);
        assert_eq!(activity.board[1].entry.subject, "general");
        assert_eq!(activity.board[1].entry.author_role, "human");
        assert_eq!(activity.board[1].entry.body, "hello everyone");
        let assigned = assign_workspace_ticket(&ws, "T01", None).unwrap();
        assert!(assigned.applied, "{}", assigned.message);
        let dag = TicketDag::load_from_file(ws.join(".prism/tickets-dag.json")).unwrap();
        assert_eq!(dag.tickets[0].assignee, prism_core::Assignee::Human);
        assert!(post_workspace_board_comment(&ws, "T01", "  ").is_err());
        assert!(submit_workspace_ticket(&ws, "T01", " ").is_err());
        let _ = std::fs::remove_dir_all(ws);
    }

    #[test]
    fn start_failures_are_reported_and_never_leave_the_status_running() {
        // 1. Unusable configuration: the call fails with the reason and writes nothing.
        let broken = temp_workspace("broken-config");
        std::fs::write(broken.join("prism.config.toml"), "this is = not [valid").unwrap();
        let err = start_workspace_run(&broken, 2, Arc::new(AtomicBool::new(false))).unwrap_err();
        assert!(err.contains("could not start"), "{err}");
        assert!(!broken.join(".prism/state").exists());

        // 2. Unknown harness: same.
        let ws = temp_workspace("bad-harness");
        initialize_project_workspace(&request(&ws, "claude")).unwrap();
        let cfg_path = ws.join("prism.config.toml");
        let mut cfg = PrismConfig::load_from_file(&cfg_path).unwrap();
        cfg.harness.active = "custom".into();
        cfg.harness.binary_path = Some("/bin/false".into());
        cfg.save_to_file(&cfg_path).unwrap();

        // 3. The run itself fails (the DAG on disk is invalid): an error event is recorded and the
        //    status is truthful. A shutdown requested earlier (window closed) is cleared first.
        let dag_path = ws.join(".prism/tickets-dag.json");
        let mut dag = TicketDag::load_from_file(&dag_path).unwrap();
        let state_before = load_or_init_workspace_run_state(&ws).unwrap();
        dag.tickets[1].depends_on = vec!["T99".into()];
        dag.save_to_file(&dag_path).unwrap();
        save_run_state(&ws, &state_before).unwrap();

        assert_eq!(shutdown_agents(), 0);
        assert!(shutdown_requested());
        let pause = Arc::new(AtomicBool::new(true));
        let result = start_workspace_run(&ws, 2, pause.clone()).unwrap();
        assert!(result.started && !result.already_running);
        assert_eq!(result.state.status, RunStatus::Running);
        assert!(
            !shutdown_requested(),
            "a new run clears an old shutdown request"
        );
        assert!(!pause.load(Ordering::SeqCst));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let final_state = loop {
            let state = load_run_state(&ws).unwrap().unwrap();
            if state.events.iter().any(|e| e.event_type == "error") {
                break state;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no error event recorded"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        assert_eq!(final_state.status, RunStatus::Blocked);
        let error = final_state
            .events
            .iter()
            .find(|e| e.event_type == "error")
            .unwrap();
        assert!(
            error.message.contains("The run stopped with an error"),
            "{}",
            error.message
        );
        assert!(error.message.contains("T99"), "{}", error.message);
        assert!(active_run_pid(&ws).is_none());
        let log = std::fs::read_to_string(events_log_path(&ws)).unwrap();
        assert!(log.contains("The run stopped with an error"));
        for dir in [broken, ws] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn activity_matches_dispatch_usage_to_board_entries_and_sums_per_ticket() {
        let ws = temp_workspace("activity");
        initialize_project_workspace(&request(&ws, "claude")).unwrap();
        let mut state = load_or_init_workspace_run_state(&ws).unwrap();
        let usage = |tokens: u64| TokenUsage {
            input_tokens: tokens,
            dispatches: 1,
            cost_micro_usd: tokens,
            ..TokenUsage::default()
        };
        let mut push = |ticket: &str, state_id: &str, tokens: u64, resumed: bool| {
            let event = RunEvent {
                config: None,
                timestamp_epoch_secs: now_secs(),
                ticket_id: Some(ticket.into()),
                milestone_id: None,
                event_type: "usage".into(),
                state: Some(state_id.into()),
                model: Some("small-model".into()),
                command: None,
                exit_code: None,
                tokens: Some(tokens as usize),
                usage: Some(usage(tokens)),
                estimated: false,
                session: Some(prism_core::SessionUse {
                    resumed,
                    idle_secs: resumed.then_some(10),
                    session_id: Some("s".into()),
                }),
                agent: None,
                message: "used".into(),
            };
            record_event(&ws, &mut state, event).unwrap();
        };
        push("T01", "implement", 5000, false);
        push("T01", "perform_qa", 700, false);
        push("T01", "implement", 300, true);
        push("T02", "implement", 40, false);

        let post = |subject: &str, kind: BoardKind, role: &str, state_id: &str| {
            append_board_entry(
                &ws,
                BoardEntry::new(subject, kind, role, "did things").state(state_id),
            )
            .unwrap();
        };
        post("T01", BoardKind::Attempt, "implement", "implement");
        post("T01", BoardKind::Gate, "orchestrator", "perform_qa");
        post("T01", BoardKind::Review, "qa", "perform_qa");
        post("T01", BoardKind::Attempt, "implement", "implement");
        post("T02", BoardKind::Comment, "human", "");

        let mut activity = collect_workspace_activity(&ws);
        // The plan's approval event comes first; the dispatches are what this test is about.
        assert_eq!(
            activity.board[0].entry.meta_str("outcome"),
            Some("plan_approved")
        );
        activity.board.remove(0);
        let tokens: Vec<Option<u64>> = activity
            .board
            .iter()
            .map(|e| e.usage.as_ref().map(TokenUsage::total_tokens))
            .collect();
        // Each dispatch's usage goes to exactly one entry; gates and comments carry none.
        assert_eq!(tokens[1], None);
        assert_eq!(tokens[2], Some(700));
        assert_eq!(tokens[4], None);
        let mut attempts = vec![tokens[0].unwrap(), tokens[3].unwrap()];
        attempts.sort_unstable();
        assert_eq!(attempts, vec![300, 5000]);

        let t01 = &activity.by_ticket["T01"];
        assert_eq!(t01.usage.total_tokens(), 6000);
        assert_eq!((t01.fresh_dispatches, t01.resumed_dispatches), (2, 1));
        assert_eq!(activity.by_ticket["T02"].usage.total_tokens(), 40);
        assert_eq!(activity.resumed.dispatches, 1);
        // The planner call recorded at creation is a fresh dispatch as well.
        assert_eq!(activity.fresh.dispatches, 4);
        assert_eq!(activity.active_run_pid, None);
        let json = serde_json::to_value(&activity.board[2]).unwrap();
        assert_eq!(
            json["kind"], "review",
            "entry fields are flattened for the UI"
        );
        assert_eq!(json["usage"]["input_tokens"], 700);
        let _ = std::fs::remove_dir_all(ws);
    }

    /// A temp workspace with the repo's config and sample DAG.
    fn phase4_workspace(prefix: &str) -> PathBuf {
        let ws = temp_workspace(prefix);
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        std::fs::create_dir_all(ws.join(".prism")).unwrap();
        std::fs::copy(
            repo_root.join(".prism").join("tickets-dag.json"),
            ws.join(".prism").join("tickets-dag.json"),
        )
        .unwrap();
        std::fs::copy(
            repo_root.join("prism.config.toml"),
            ws.join("prism.config.toml"),
        )
        .unwrap();
        ws
    }

    #[test]
    fn gate_decisions_reach_the_core_and_a_rejection_needs_a_note() {
        let ws = phase4_workspace("gate");
        // Park T05 at a human gate, as the runner does.
        let mut state = load_or_init_workspace_run_state(&ws).unwrap();
        {
            let ts = state.tickets.get_mut("T05").unwrap();
            let current = ts.state_machine.current_index;
            ts.state_machine.states[current].kind = Some(prism_core::StepKind::HumanGate);
            ts.status = TicketStatus::AwaitingHuman;
            ts.awaiting_approval = Some(ts.state_machine.states[current].id.clone());
        }
        save_run_state(&ws, &state).unwrap();

        let err = decide_workspace_ticket_gate(&ws, "T05", false, "  ").unwrap_err();
        assert!(err.contains("what should change"), "{err}");
        // A ticket that is not at a gate is refused by the core, with its reason.
        let err = decide_workspace_ticket_gate(&ws, "T06", true, "").unwrap_err();
        assert!(err.contains("not waiting for approval"), "{err}");

        let result = decide_workspace_ticket_gate(&ws, "T05", true, "fine").unwrap();
        assert!(result.applied && !result.run_active);
        assert!(result.message.contains("approved"));
        let ts = &result.state.tickets["T05"];
        assert_eq!(ts.status, TicketStatus::InProgress);
        assert!(ts.awaiting_approval.is_none());
        let decision = ts
            .gate_decision
            .as_ref()
            .expect("the runner acts on it next");
        assert!(decision.approved);
        assert_eq!(decision.note, "fine");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn settings_round_trip_roles_and_fallbacks_and_activity_reports_harness_usage() {
        let ws = phase4_workspace("agents");
        // What the Settings screen sends: the whole config as JSON, "wait" spelled "none".
        let mut json = serde_json::to_value(load_full_prism_config(&ws).unwrap()).unwrap();
        json["roles"] = serde_json::json!({
            "implement": { "harness": "claude", "model": "claude-haiku-5-5", "fallback": null },
            "qa": { "harness": "claude", "model": "claude-sonnet-5", "fallback": "none" },
            "planner": {
                "harness": null,
                "model": "planning",
                "fallback": { "harness": "opencode", "model": "inkling-2-mini" }
            }
        });
        json["fallbacks"] = serde_json::json!([
            {
                "harness": "claude",
                "model": "claude-haiku-5-5",
                "to": { "harness": "opencode", "model": "claude-agent/claude-haiku-5-5" }
            },
            { "harness": "opencode", "model": "claude-agent/claude-haiku-5-5", "to": "none" }
        ]);
        let config: PrismConfig = serde_json::from_value(json).unwrap();
        save_full_prism_config(&ws, &config).unwrap();

        let saved = load_full_prism_config(&ws).unwrap();
        assert_eq!(saved.roles, config.roles);
        assert_eq!(saved.fallbacks, config.fallbacks);
        assert_eq!(
            saved.roles["qa"].fallback,
            Some(prism_core::FallbackTarget::None)
        );
        assert!(saved.roles["planner"].harness.is_none());
        let text = std::fs::read_to_string(ws.join("prism.config.toml")).unwrap();
        assert!(text.contains("[roles.implement]") && text.contains("[[fallbacks]]"));
        // Back to the UI the same way.
        let back = serde_json::to_value(&saved).unwrap();
        assert_eq!(back["roles"]["qa"]["fallback"], "none");
        assert_eq!(back["fallbacks"][1]["to"], "none");
        assert_eq!(back["fallbacks"][0]["to"]["harness"], "opencode");

        // Activity carries the per-harness totals and the fallback share for the usage panel.
        let mut state = load_or_init_workspace_run_state(&ws).unwrap();
        let usage = TokenUsage {
            input_tokens: 900,
            output_tokens: 100,
            dispatches: 1,
            ..TokenUsage::default()
        };
        state.usage_by_model.insert("m".into(), usage.clone());
        state
            .usage_by_harness
            .insert("opencode".into(), usage.clone());
        state.usage_on_fallback = usage.clone();
        save_run_state(&ws, &state).unwrap();
        let activity = collect_workspace_activity(&ws);
        assert_eq!(activity.usage_by_harness["opencode"], usage);
        assert_eq!(activity.usage_on_fallback.dispatches, 1);
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn the_window_opens_at_the_default_size_centred_and_never_fills_the_screen_by_itself() {
        let prefs = WindowPrefs::default();
        assert_eq!((prefs.default_width, prefs.default_height), (1920, 1080));
        assert!(prefs.remember_geometry && !prefs.reopen_maximized);
        let screen = |w, h| ScreenArea {
            x: 0,
            y: 0,
            width: w,
            height: h,
        };

        // Larger screens: the default size, centred.
        for (w, h) in [(2560, 1440), (3840, 2160)] {
            let p = initial_window_placement(&prefs, &[screen(w, h)], 0);
            assert_eq!((p.width, p.height), (1920, 1080));
            assert_eq!(
                (p.x, p.y),
                (((w - 1920) / 2) as i32, ((h - 1080) / 2) as i32)
            );
            assert!(!p.maximized);
        }
        // A 1920x1080 screen or smaller: about 85% of it, with a margin all round.
        let p = initial_window_placement(&prefs, &[screen(1920, 1080)], 0);
        assert_eq!((p.width, p.height), (1632, 918));
        assert_eq!((p.x, p.y), (144, 81));
        let p = initial_window_placement(&prefs, &[screen(1366, 768)], 0);
        assert_eq!((p.width, p.height), (1161, 652));
        // Never below the minimum, never maximised on its own.
        let p = initial_window_placement(&prefs, &[screen(1100, 700)], 0);
        assert_eq!((p.width, p.height), (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT));
        assert!(!p.maximized);
        // The primary monitor is used, wherever it sits.
        let second = ScreenArea {
            x: 2560,
            y: 0,
            width: 3840,
            height: 2160,
        };
        let p = initial_window_placement(&prefs, &[screen(2560, 1440), second], 1);
        assert_eq!((p.x, p.y), (2560 + 960, 540));

        // A remembered geometry is used while it fits on a monitor...
        let saved = SavedGeometry {
            x: 3000,
            y: 100,
            width: 1400,
            height: 900,
            maximized: true,
        };
        let remembered = WindowPrefs {
            last: Some(saved),
            ..WindowPrefs::default()
        };
        let p = initial_window_placement(&remembered, &[screen(2560, 1440), second], 0);
        assert_eq!((p.x, p.y, p.width, p.height), (3000, 100, 1400, 900));
        assert!(
            !p.maximized,
            "closing maximised does not reopen maximised unless asked"
        );
        // ...falls back to the default, centred, when that monitor is gone...
        let p = initial_window_placement(&remembered, &[screen(2560, 1440)], 0);
        assert_eq!((p.x, p.y, p.width, p.height), (320, 180, 1920, 1080));
        // ...and is ignored when the user turned remembering off.
        let forget = WindowPrefs {
            remember_geometry: false,
            ..remembered.clone()
        };
        let p = initial_window_placement(&forget, &[screen(2560, 1440), second], 0);
        assert_eq!((p.width, p.height), (1920, 1080));
        // Reopen maximised only when asked and it was closed maximised.
        let asked = WindowPrefs {
            reopen_maximized: true,
            ..remembered
        };
        assert!(initial_window_placement(&asked, &[screen(2560, 1440), second], 0).maximized);

        // The preference file is the app's own, and Settings never loses the remembered place.
        let dir = temp_workspace("window-prefs");
        let path = dir.join("nested").join("window.json");
        assert_eq!(load_window_prefs(&path), WindowPrefs::default());
        save_window_prefs(&path, &asked).unwrap();
        assert_eq!(load_window_prefs(&path), asked);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prompt_files_are_listed_edited_diffed_and_restored_only_on_request() {
        let ws = phase4_workspace("prompt-files");
        let files = list_workspace_prompt_files(&ws);
        let frame = ".prism/prompts/slice/frame.md";
        let status = |files: &[prism_core::prompts::PromptFileStatus], path: &str| {
            files
                .iter()
                .find(|f| f.path == path)
                .unwrap()
                .status
                .clone()
        };
        assert_eq!(status(&files, frame), "default");
        assert!(files.iter().any(|f| f.group == "agents"));
        assert!(files.iter().any(|f| f.group == "notes"));

        let original = read_workspace_prompt_file(&ws, frame).unwrap();
        assert!(original.diff.is_empty());
        assert_eq!(
            original.default_content.as_deref(),
            Some(original.content.as_str())
        );
        let edited = original.content.replace("\ntask:\n", "\n# Our task\n");
        let saved = save_workspace_prompt_file(&ws, frame, &edited).unwrap();
        assert!(saved.diff.contains("+ # Our task") && saved.diff.contains("- task:"));
        assert_eq!(status(&list_workspace_prompt_files(&ws), frame), "modified");
        // Listing (which populates what is missing) never touches an edited file.
        assert_eq!(std::fs::read_to_string(ws.join(frame)).unwrap(), edited);

        assert!(save_workspace_prompt_file(&ws, frame, "  ").is_err());
        assert!(save_workspace_prompt_file(&ws, "../outside.md", "x").is_err());
        assert!(read_workspace_prompt_file(&ws, "prism.config.toml").is_err());
        assert!(read_workspace_prompt_file(&ws, ".prism/prompts/../../etc/x.md").is_err());

        assert_eq!(
            restore_workspace_prompt_files(&ws, Some(frame)).unwrap(),
            vec![frame.to_string()]
        );
        assert_eq!(status(&list_workspace_prompt_files(&ws), frame), "default");
        save_workspace_prompt_file(&ws, frame, &edited).unwrap();
        save_workspace_prompt_file(&ws, ".prism/prompts/shared/rules.md", "mine\n").unwrap();
        let restored = restore_workspace_prompt_files(&ws, None).unwrap();
        assert!(restored.contains(&frame.to_string()));
        assert!(restored.contains(&".prism/prompts/shared/rules.md".to_string()));
        assert!(restore_workspace_prompt_files(&ws, Some(".prism/agents/mine.md")).is_err());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn the_default_configuration_names_nobodys_own_models_or_machines() {
        let text = serde_json::to_string(&default_prism_config()).unwrap();
        for personal in ["ts.net", "tailnet", "inkling", "dev-harness", "http"] {
            assert!(
                !text.to_lowercase().contains(personal),
                "default config still contains `{personal}`:\n{text}"
            );
        }
        assert!(default_models_config().endpoints.is_empty());
        assert!(default_models_config().aliases.is_empty());
    }

    #[test]
    fn a_fresh_project_defaults_to_claude_with_the_stronger_and_faster_models() {
        let cfg = default_prism_config();
        assert_eq!(cfg.harness.active, "claude");
        assert_eq!(cfg.planning.default_model, "claude-sonnet-5-5");
        assert_eq!(cfg.planning.default_execution_model, "claude-haiku-5-5");
        // The browser preview mirrors these in one TypeScript file; keep it in step.
        let ts = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/api/starterDefaults.ts"),
        )
        .unwrap();
        for value in [
            prism_core::STARTER_HARNESS,
            prism_core::STARTER_PLANNING_MODEL,
            prism_core::STARTER_EXECUTION_MODEL,
        ] {
            assert!(
                ts.contains(&format!("'{value}'")),
                "starterDefaults.ts lacks {value}"
            );
        }
    }

    #[test]
    fn prerequisites_are_checked_before_a_project_exists() {
        let ws = temp_workspace("prereq");
        let statuses = check_workspace_prerequisites(
            &ws,
            Some(vec![
                prism_core::dag::Prerequisite {
                    name: "shell".into(),
                    check: "true".into(),
                    install_hint: String::new(),
                },
                prism_core::dag::Prerequisite {
                    name: "unobtainium".into(),
                    check: "false".into(),
                    install_hint: "Get it from the vendor.".into(),
                },
            ]),
        )
        .unwrap();
        assert!(statuses[0].present && !statuses[1].present);
        assert!(prism_core::describe_missing_prerequisites(&statuses)
            .contains("unobtainium is not installed. Get it from the vendor."));
        let _ = std::fs::remove_dir_all(&ws);
    }
}

#[cfg(test)]
mod app_settings_tests {
    use super::*;

    #[test]
    fn extras_are_found_in_the_project_and_the_tool_and_only_by_name() {
        let base = crate::test_tmp::registered(format!("prism-extras-{}", std::process::id()));
        let root = base.join("project");
        let home = base.join("home");
        std::fs::create_dir_all(root.join(".claude/skills/grill-me")).unwrap();
        std::fs::write(root.join(".claude/skills/grill-me/SKILL.md"), "x").unwrap();
        std::fs::create_dir_all(root.join(".claude/skills/not-a-skill")).unwrap();
        std::fs::write(
            root.join(".mcp.json"),
            r#"{"mcpServers":{"filesystem":{"command":"secret-command","env":{"KEY":"s3cret"}}}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(home.join(".claude/skills/to-spec")).unwrap();
        std::fs::write(home.join(".claude/skills/to-spec/SKILL.md"), "x").unwrap();
        std::fs::write(home.join(".claude.json"), r#"{"mcpServers":{"sqlite":{}}}"#).unwrap();
        let found = detect_extras_in(&root, Some(&home));
        let names = |l: &[ExtraItem]| {
            l.iter()
                .map(|i| format!("{}:{}", i.name, i.source))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&found.skills),
            vec!["grill-me:project", "to-spec:tool"]
        );
        assert_eq!(
            names(&found.mcp_servers),
            vec!["filesystem:project", "sqlite:tool"]
        );
        assert!(!serde_json::to_string(&found).unwrap().contains("secret"));
        assert_eq!(
            detect_extras_in(&base.join("none"), None),
            DetectedExtras::default()
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn recent_projects_are_deduplicated_ordered_and_capped() {
        let mut s = AppSettings::default();
        note_project_opened(&mut s, "/a");
        note_project_opened(&mut s, "/b");
        note_project_opened(&mut s, "/a");
        assert_eq!(s.recent_projects, vec!["/a", "/b"]);
        assert_eq!(s.last_project.as_deref(), Some("/a"));
        for i in 0..30 {
            note_project_opened(&mut s, &format!("/p{i}"));
        }
        assert_eq!(s.recent_projects.len(), MAX_RECENT_PROJECTS);
        assert_eq!(s.recent_projects[0], "/p29");
        note_project_forgotten(&mut s, "/p29");
        assert_eq!(s.last_project, None);
        assert!(!s.recent_projects.contains(&"/p29".to_string()));
    }

    #[test]
    fn settings_round_trip_and_missing_file_is_default() {
        let dir = crate::test_tmp::registered(format!("prism-app-settings-{}", std::process::id()));
        let file = dir.join("nested").join("app-settings.json");
        assert_eq!(load_app_settings(&file), AppSettings::default());
        let mut s = AppSettings::default();
        note_project_opened(&mut s, dir.to_str().unwrap());
        save_app_settings(&file, &s).unwrap();
        assert_eq!(load_app_settings(&file), s);
        let view = recent_projects_view(&s);
        assert!(view.recent[0].exists);
        assert_eq!(view.last.as_deref(), dir.to_str());
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(load_app_settings(&file), AppSettings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_cards_follow_the_recent_list_and_report_missing_and_damaged_folders() {
        let base = crate::test_tmp::registered(format!("prism-cards-{}", std::process::id()));
        let good = base.join("good");
        let damaged = base.join("damaged");
        std::fs::create_dir_all(good.join(".prism")).unwrap();
        std::fs::create_dir_all(damaged.join(".prism")).unwrap();
        std::fs::write(damaged.join(".prism").join("tickets-dag.json"), "{ nope").unwrap();
        let gone = base.join("gone");
        let cards = project_cards(
            &[
                gone.display().to_string(),
                damaged.display().to_string(),
                good.display().to_string(),
            ],
            std::slice::from_ref(&good),
            &good,
        );
        assert_eq!(
            cards.len(),
            3,
            "an open folder already listed is not repeated"
        );
        assert!(!cards[0].exists && cards[0].summary.is_none() && cards[0].problem.is_none());
        assert_eq!(cards[0].name, "gone");
        assert!(cards[1].exists && cards[1].summary.is_none() && cards[1].problem.is_some());
        assert!(cards[2].exists);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn plan_request_carries_the_harness_with_a_default() {
        let req: GenerateProjectPlanRequest = serde_json::from_str(
            r#"{"project_name":"x","target_user":"","core_workflows":"","constraints":""}"#,
        )
        .unwrap();
        assert_eq!(req.harness, "");
        let req: GenerateProjectPlanRequest = serde_json::from_str(
            r#"{"project_name":"x","target_user":"","core_workflows":"","constraints":"","harness":"codex"}"#,
        )
        .unwrap();
        assert_eq!(req.harness, "codex");
    }
}

#[cfg(test)]
#[path = "../../tests/support/tempdir.rs"]
mod test_tmp;
