pub mod agents;
pub mod board;
pub mod budget;
pub mod cli;
pub mod clone;
pub mod cmdspec;
pub mod computer_check;
pub mod config;
pub mod dag;
pub mod decisions;
pub mod design;
pub mod detect;
pub mod domains;
pub mod endpoint_bridge;
pub mod escalation;
pub mod factory_files;
pub mod fingerprint;
pub mod fs_util;
pub mod gitread;
pub mod harness;
pub mod harness_detect;
pub mod heavy;
pub mod http;
pub mod import;
pub mod increment;
pub mod launcher;
pub mod model_entries;
pub mod nav;
pub mod pack_check;
pub mod pack_cli;
pub mod pack_install;
pub mod pack_run;
pub mod pack_ui;
pub mod packs;
pub mod permissions;
pub mod plan_gen;
pub mod planner;
pub mod preflight;
pub mod pricing;
pub mod process_util;
pub mod prompts;
pub mod provisioning;
pub mod real_app;
pub mod run_control;
pub mod runner;
pub mod scaffold;
pub mod scope;
pub mod scope_app;
pub mod scope_cli;
pub mod scratch;
pub mod screening;
pub mod standup;
pub mod state_machine;
#[cfg(test)]
#[path = "../tests/support/tempdir.rs"]
mod test_tmp;
pub mod workflow;
pub mod worktree;

pub use agents::{
    capture_usage_limit, choose_agent, detect_usage_limit, parse_clock_time, parse_duration_secs,
    parse_resume_time, probe_pair, resolve_role_agent, resolve_state_agent, AgentChoice,
    CliHarnessRegistry, HarnessRegistry, LimitCapture, ProbeResult, ResolvedAgent,
    SingleAdapterRegistry, UsageLimit, LIMIT_CAPTURES_REL_DIR,
};
pub use board::{
    append_board_entry, board_archive_path, board_path, compact_board, compact_board_with_limits,
    format_board, format_board_with, milestone_subject, read_board, render_prompt_sections,
    render_resume_sections, BoardEntry, BoardKind, ThreadContext, BOARD_ARCHIVE_REL_PATH,
    BOARD_KEEP_ENTRIES, BOARD_MAX_ENTRIES, BOARD_REL_PATH,
};
pub use cli::CliError;
pub use computer_check::{check_computer, ClaudeCheck, ComputerCheck, ToolCheck};
pub use config::{
    normalize_harness_name, split_harness_model, AcceptanceConfig, AcceptanceMode, AgentPair,
    ConfigError, ConfigValidationError, FallbackRule, FallbackTarget, HarnessOverride,
    ModelEndpointConfig, ModelsConfig, PrismConfig, RoleConfig, RunnerConfig, SessionReuse,
    Severity, StandupReviewConfig, ValidationReport, DEFAULT_CLAUDE_TOOLS, DEFAULT_MAX_QA_ROUNDS,
    DEFAULT_MAX_USAGE_WAIT_SECS, DEFAULT_RESUME_MAX_CONTEXT_TOKENS, DEFAULT_RESUME_MAX_IDLE_SECS,
    DEFAULT_SPEC_PATH, DEFAULT_THREAD_BUDGET_CHARS, DEFAULT_USAGE_PROBE_SECS,
};
pub use dag::{
    check_project_format, newer_format_message, plan_format_at, Assignee, Conventions, DagError,
    DagLoadError, FormatVersion, ModelAssignment, PlanStats, Prerequisite, ReleaseMilestone,
    Ticket, TicketDag, TicketKind, TicketStatus, PRISM_FORMAT,
};
pub use harness::{
    check_model_endpoint, discover_endpoint_models, find_executable_in_path_env,
    generate_prism_cli_skill, load_models_cache, models_cache_path, normalize_openai_endpoint_url,
    parse_agent_signal, parse_agy_json_envelope, parse_claude_json_envelope,
    parse_claude_models_from_help_and_settings, parse_discovered_models_output,
    parse_openai_models_response, read_api_key_file, render_prism_cli_skill,
    resolve_antigravity_binary, resolve_antigravity_binary_in_path, resolve_model_catalog,
    resolve_model_catalog_cached_or_configured, save_models_cache, skill_file_path,
    validate_model_selection, AgyJsonEnvelope, ClaudeJsonEnvelope, CliHarnessAdapter,
    CurlHttpProbeClient, HarnessAdapter, HarnessCommandSpec, HarnessError, HarnessInvocation,
    HarnessKind, HarnessOutput, HttpProbeClient, HttpProbeResponse, ModelCacheEntry, ModelCatalog,
    ModelCheckReport, ModelPolicyError, PermissionDenial, SessionSupport, TokenUsage,
    MODELS_CACHE_REL_PATH, PRISM_CLI_SKILL_NAME,
};
pub use harness_detect::{detect_harnesses, detect_harnesses_for, HarnessInfo};
pub use launcher::{
    latest_stable_tag, launch_workspace_app, LaunchConfig, LaunchMode, LaunchResult,
    LaunchTargetConfig, LauncherError, LAUNCH_CONFIG_REL_PATH,
};
pub use model_entries::{build_model_entries, ModelEntry, ModelSource};
pub use plan_gen::{
    apply_plan_decisions_with, apply_project_setup, default_starter_config, generate_plan,
    generate_plan_with, lint_plan, lint_plan_with, render_outline_prompt, resolve_plan_models,
    starter_config, write_project_workspace, EpicSummary, GeneratedPlan, LintFinding, PlanGenError,
    PlanOptions, PlanProgress, PlanRequest, PlanningCall, ProjectFiles, ProjectSetup, PromptSource,
    ScratchDir, MAX_ACCEPTANCE_CRITERIA, MAX_SLICES_PER_MILESTONE, PLAN_STAGE_REL_DIR,
    STARTER_EXECUTION_MODEL, STARTER_HARNESS, STARTER_PLANNING_MODEL,
};
pub use planner::{
    apply_plan, parse_planner_plan, NewTicketSpec, PlanAction, PlanSubject, PlannerPlan,
};
pub use process_util::{
    clear_shutdown_request, request_shutdown, shutdown_requested, terminate_all_children,
};
pub use runner::{
    acceptance_subject, active_run_pid, approve_acceptance, assign_ticket, check_prerequisites,
    decide_ticket_gate, describe_missing_prerequisites, doctor, events_log_path, format_epoch_utc,
    init_run_state_from_workspace, is_provider_unavailable, load_run_state, override_decision,
    planner_agent, planner_guidance, post_board_comment, record_event, record_planner_usage,
    record_planner_usage_on, request_pause_run, resolve_milestone_block, resolve_role_model,
    resolve_ticket_escalation, run_orchestrator, run_orchestrator_with_registry, run_state_path,
    save_run_state, submit_ticket, AcceptanceIssue, AcceptancePhase, AcceptanceState,
    AcceptanceSummary, AgentUse, AutoDecision, CommandExecutionLog, CommandRunner, ControlRequest,
    EscalationRecord, GateDecision, HumanHint, HumanOption, HumanRequest, MilestoneReplan,
    PrerequisiteStatus, RoundRecord, RunEvent, RunLock, RunState, RunStatus, RunnerError,
    RunnerOptions, SessionRecord, SessionUse, ShellCommandRunner, TicketRunState, TicketUsageWait,
    UsageWait, EVENTS_LOG_REL_PATH, INBOX_REL_PATH, MAX_EVENTS_IN_RUN_STATE,
    MAX_REPLANS_PER_SUBJECT, PLANNER_RESOLVABLE_KINDS, PROBE_ROLE, RUN_LOCK_REL_PATH,
    RUN_STATE_REL_PATH,
};
pub use standup::{
    build_tts_adapter, default_manifest_path, generate_milestone_review, load_demo_manifest,
    verify_milestone_coverage, CliPlaywrightAdapter, DemoManifest, DemoSegment, KokoroTtsAdapter,
    MockPlaywrightAdapter, MockTtsAdapter, NarrationTrack, PlaywrightCaptureAdapter,
    PlaywrightCaptureRequest, ReviewArtifactManifest, ReviewGenerationReport, StandupError,
    TtsAdapter, TtsCommandSpec, TtsSynthesisRequest,
};
pub use state_machine::{
    AgentSignal, MachineKind, OnExhausted, StateDefinition, StateMachine, StateMachineError,
    StateRole, StateScope, StepKind, TestStrategy, TransitionPolicy, TransitionRecord,
};
pub use worktree::{WorktreeCleanReport, WorktreeError, WorktreeInfo, WorktreeManager};
