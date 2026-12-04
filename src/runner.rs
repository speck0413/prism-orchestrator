use crate::agents::{
    capture_usage_limit, choose_agent, probe_delay_secs, probe_pair, resolve_role_agent,
    resolve_state_agent, usage_limit_from_error, AgentChoice, HarnessRegistry, ResolvedAgent,
    SingleAdapterRegistry, UsageLimit, HIGH_STAKES_ROLE, PHASE_USAGE_PROBE,
};
use crate::board::{
    append_board_entry, board_cursor, compact_board, milestone_subject, read_board,
    render_prompt_sections_with, render_resume_sections_with, BoardEntry, BoardKind, ThreadContext,
};
use crate::config::{split_harness_model, AgentPair, ConfigError, PrismConfig, SessionReuse};
use crate::dag::{
    Assignee, DagError, DagLoadError, ReleaseMilestone, Ticket, TicketDag, TicketStatus,
};
use crate::harness::{
    resolve_model_catalog_cached_or_configured, validate_model_selection, HarnessAdapter,
    HarnessError, HarnessInvocation, HarnessOutput, SessionSupport, TokenUsage,
};
use crate::planner::{
    apply_plan, build_planner_prompt, parse_planner_plan, PlanOutcome, PlanSubject,
    PlannerPromptInput,
};
use crate::process_util::shutdown_requested;
use crate::prompts::{render as render_prompt, Data as PromptData};
pub use crate::run_control::{
    active_run_pid, append_inbox_request, drain_inbox, inbox_path, run_lock_path, ControlRequest,
    RunLock, INBOX_REL_PATH, RUN_LOCK_REL_PATH,
};
use crate::standup::{
    build_tts_adapter, default_manifest_path, generate_milestone_review, CliPlaywrightAdapter,
    MockPlaywrightAdapter, PlaywrightCaptureAdapter, StandupError,
};
use crate::state_machine::{
    fail_target_index, is_repair_step, AgentSignal, MachineKind, OnExhausted, StateDefinition,
    StateMachine, StateMachineError, StateRole, StepKind,
};
use crate::worktree::{WorktreeError, WorktreeManager};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;

mod acceptance;
mod base;
mod decide;
mod escalate;
pub(crate) mod human;
mod review;
pub use acceptance::{
    acceptance_subject, approve_acceptance, round_dir_rel, unplanned_issue_ids, AcceptanceIssue,
    AcceptancePhase, AcceptanceState, AcceptanceSummary, RoundRecord,
};
pub use base::{base_subject, BaseBroken};
pub use decide::AutoDecision;
pub use human::{HumanHint, HumanOption, HumanRequest};
pub use review::{review_subject, ReviewHold, ReviewRound};

/// Relative path under the workspace root for crash-recoverable orchestrator run state.
pub const RUN_STATE_REL_PATH: &str = ".prism/state/run-state.json";

/// Relative path under the workspace root of the append-only log holding every run event.
pub const EVENTS_LOG_REL_PATH: &str = ".prism/state/events.jsonl";

/// Most recent events kept inside `run-state.json`; the full history lives in `events.jsonl`.
pub const MAX_EVENTS_IN_RUN_STATE: usize = 500;

/// Case-insensitive markers in a failed harness's output that mean the model provider is
/// temporarily unavailable (rate limited, overloaded, out of quota, or login expired). Such
/// failures are retried with `[runner].backoff_secs` instead of blocking the ticket at once.
pub const PROVIDER_UNAVAILABLE_MARKERS: &[&str] = &[
    "rate limit",
    "rate_limit",
    "429",
    "too many requests",
    "overloaded",
    "usage limit",
    "quota",
    "service unavailable",
    "authentication_error",
    "invalid api key",
    "token has expired",
    "unauthorized",
];

/// Default maximum autonomous planner interventions per ticket or milestone before it is left for
/// a human (`[runner].max_replans_per_subject`).
pub const MAX_REPLANS_PER_SUBJECT: u32 = 3;

/// Maximum post-merge gate failures per ticket before the planner is asked to re-scope it.
const MAX_MERGE_GATE_FAILURES: u32 = 3;

/// Escalation kinds the autonomous planner resolves without a human. Every other kind
/// (`blocked`, `environment_blocker`, `harness_unavailable`, `worker_panic`, `worker_error`)
/// waits for a human.
pub const PLANNER_RESOLVABLE_KINDS: &[&str] = &[
    "escalate_to_planning",
    "step_cap",
    "merge_gate_failed",
    "required_command_failed",
    "rework_loop",
    "budget_exceeded",
    "declared_deviation",
    "decision",
];

/// Board/usage role of the autonomous planner.
pub const PLANNER_ROLE: &str = "planner";

/// Board role of entries PRISM writes itself.
pub const ORCHESTRATOR_ROLE: &str = "orchestrator";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Idle,
    Running,
    Paused,
    Blocked,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscalationRecord {
    pub ticket_id: String,
    /// `"escalate_to_planning"` | `"blocked"` | `"required_command_failed"` | `"step_cap"` |
    /// `"merge_gate_failed"` | `"rework_loop"` | `"budget_exceeded"` | `"harness_unavailable"` |
    /// `"worker_panic"` | `"worker_error"` | `"declared_deviation"` | `"environment_blocker"` (see
    /// [`PLANNER_RESOLVABLE_KINDS`])
    pub kind: String,
    pub target_planning_state: Option<String>,
    pub reason: String,
    pub resolved: bool,
    pub resolution_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandExecutionLog {
    pub command: String,
    pub exit_code: Option<i32>,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    /// Set when the command was killed for running past its time limit (seconds): a timeout is
    /// reported as such, never as a plain failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_out_after_secs: Option<u64>,
    /// The file holding the full output, when it is longer than the tail kept in `stdout` and
    /// `stderr` (see [`CommandTracker`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_file: Option<String>,
    /// Files the command's tool wrote its own logs to (its `logs` setting), paths only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_logs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEvent {
    pub timestamp_epoch_secs: u64,
    pub ticket_id: Option<String>,
    pub milestone_id: Option<String>,
    /// `"state_transition"` | `"command_exit"` | `"escalation"` | `"milestone_e2e"` | `"merge"` | `"info"` |
    /// `"error"` | `"usage"` (one per completed agent dispatch, carrying `usage`) | `"planner"`
    /// (one per decision of the autonomous planner)
    pub event_type: String,
    pub state: Option<String>,
    pub model: Option<String>,
    pub command: Option<String>,
    pub exit_code: Option<i32>,
    pub tokens: Option<usize>,
    /// Token usage of the agent dispatch this event reports (only on `"usage"` events).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
    /// True when `usage` was guessed from text length because the harness reported none.
    #[serde(default)]
    pub estimated: bool,
    /// On the `"usage"` event of a ticket dispatch: whether it resumed an agent session, and how
    /// long that session had been idle. With `usage.cache_read_input_tokens` and
    /// `usage.cache_creation_input_tokens` this gives the cache-hit ratio of resumes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionUse>,
    /// On `"usage"` events: the harness + model pair that actually ran the dispatch, and whether
    /// it was a fallback for an exhausted pair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentUse>,
    /// On `"usage"` events (and, with the per-file map, `"run_config"` events): the fingerprint of
    /// the configuration that produced the dispatch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<crate::fingerprint::ConfigRecord>,
    pub message: String,
}

/// The pair that ran one dispatch (see [`RunEvent::agent`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentUse {
    pub harness: String,
    pub model: String,
    /// True when the dispatch ran on a fallback pair because the role's own pair was out of usage.
    #[serde(default)]
    pub fallback: bool,
}

impl AgentUse {
    pub fn new(pair: &AgentPair, fallback: bool) -> Self {
        Self {
            harness: pair.harness.clone(),
            model: pair.model.clone(),
            fallback,
        }
    }
}

/// An agent pair that ran out of usage, and what waits for it (`RunState::waiting_for_usage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageWait {
    pub pair: AgentPair,
    /// When the pair was first found exhausted.
    pub since_epoch_secs: u64,
    /// When the harness said the allowance resets, if it said.
    #[serde(default)]
    pub resume_at_epoch_secs: Option<u64>,
    /// When PRISM next checks the pair with a one-line probe.
    pub next_probe_at_epoch_secs: u64,
    /// The harness's own words.
    pub reason: String,
    /// Probes made so far.
    #[serde(default)]
    pub probes: u32,
    /// True once `[runner].max_usage_wait_secs` has passed: work that needs this pair now blocks
    /// for a human instead of waiting. Probing continues.
    #[serde(default)]
    pub gave_up: bool,
    /// Tickets waiting for this pair right now.
    #[serde(default)]
    pub tickets: Vec<String>,
}

/// The usage wait of one ticket (`TicketRunState::waiting_for_usage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketUsageWait {
    pub harness: String,
    pub model: String,
    pub since_epoch_secs: u64,
    #[serde(default)]
    pub resume_at_epoch_secs: Option<u64>,
}

/// A human's decision on a ticket parked at a human gate, until the runner acts on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateDecision {
    pub state_id: String,
    pub approved: bool,
    #[serde(default)]
    pub note: String,
}

/// How one dispatch used an agent session (see [`RunEvent::session`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionUse {
    /// True when the dispatch continued an earlier session with a delta prompt.
    pub resumed: bool,
    /// Seconds since the resumed session was last used (`None` for a fresh dispatch).
    #[serde(default)]
    pub idle_secs: Option<u64>,
    /// Session the dispatch ran in, when the harness has sessions.
    #[serde(default)]
    pub session_id: Option<String>,
}

/// One live agent session of a ticket (one per state role).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub session_id: String,
    pub last_used_epoch_secs: u64,
    /// Dispatches that ran in this session so far.
    pub dispatches: u32,
    /// Approximate context size after its last dispatch (see `TokenUsage::context_tokens`).
    pub last_context_tokens: u64,
    /// Model the session runs on; a session is never resumed on a different model.
    #[serde(default)]
    pub model: String,
    /// Harness the session lives in; a session is never resumed across harnesses.
    #[serde(default)]
    pub harness: String,
    /// Newest board entry the agent had been shown; a resume sends only what came after it.
    #[serde(default)]
    pub board_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketRunState {
    pub ticket_id: String,
    pub status: TicketStatus,
    pub state_machine: StateMachine,
    pub resolved_model: String,
    pub worktree_branch: Option<String>,
    pub worktree_path: Option<String>,
    pub context_tokens: usize,
    pub attempts: usize,
    pub escalation: Option<EscalationRecord>,
    #[serde(default)]
    pub pending_resolution_note: Option<String>,
    #[serde(default)]
    pub last_command_logs: Vec<CommandExecutionLog>,
    /// Post-merge gate failures for this ticket (see `[git].merge_gate_commands`).
    #[serde(default)]
    pub merge_gate_failures: u32,
    /// Times QA has sent this ticket back since it was last (re)planned (see `[runner].max_qa_rounds`).
    #[serde(default)]
    pub qa_rounds: u32,
    /// Summary of the last accepted advance out of the implement-role state (the merge handoff).
    #[serde(default)]
    pub last_implement_summary: Option<String>,
    /// Live agent sessions of this ticket, keyed by state role (`implement`, `qa`, `test_author`).
    #[serde(default)]
    pub sessions: HashMap<String, SessionRecord>,
    /// Failures per state ID since the ticket was last (re)planned (see a state's `max_rounds`).
    /// The legacy `qa` role counts in `qa_rounds` instead.
    #[serde(default)]
    pub fail_rounds: HashMap<String, u32>,
    /// For a repair step entered because another state failed: repair state ID -> the state its
    /// `advance` returns to.
    #[serde(default)]
    pub repair_return: HashMap<String, String>,
    /// A human gate decision the runner has not acted on yet.
    #[serde(default)]
    pub gate_decision: Option<GateDecision>,
    /// Set while the ticket is parked at a human gate: the ID of that state.
    #[serde(default)]
    pub awaiting_approval: Option<String>,
    /// Set while the ticket waits for an exhausted agent pair to come back.
    #[serde(default)]
    pub waiting_for_usage: Option<TicketUsageWait>,
    /// True while the rework-target state resolves a merge conflict: its summary then does not
    /// replace the implementer's own handoff summary.
    #[serde(default)]
    pub conflict_rework: bool,
    /// Prerequisites this ticket needs that are missing on this computer; while it is not empty
    /// the ticket waits for the person (status `awaiting_human`).
    #[serde(default)]
    pub missing_prerequisites: Vec<String>,
    /// Set while the ticket waits for the integration branch to be fixed: the command that fails
    /// on the integration branch itself (see `base_broken` in the run state).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for_base: Option<String>,
    /// Set when the ticket was parked on another ticket's work (`blocked`, kind `dependency`):
    /// at its next dispatch PRISM merges the integration branch into the worktree.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sync_base: bool,
    /// Set while the ticket waits (status `awaiting_human`) for a person to answer the request
    /// with this key (see `human_requests` in the run state).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awaiting_request: Option<String>,
    /// Dispatches of this ticket whose changes outside the scope the guard put back; the second
    /// raises a `scope_too_narrow` request (reset when a person answers it).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub scope_guard_hits: u32,
    /// The host-fault signature this ticket already got one plain retry for: only a repeat of
    /// the same fault counts (see `base::park_if_base_broken`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_retry: Option<String>,
    /// The command whose timeout-looking failure this ticket already got one quiet retry for
    /// (see `base::park_if_base_broken`): not charged, and only once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_retry: Option<String>,
    /// The run's `setup_generation` when this ticket's worker prepared its worktree: a ticket
    /// whose generation is behind the run's checked out before the planner's setup fix, so a
    /// gate failure there says nothing about the integration branch (see `park_if_base_broken`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub setup_generation: u32,
    /// Setup commands the agents of this ticket registered with `setup_commands_add` and PRISM
    /// accepted; they join the plan's `setup_commands` when the ticket merges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_commands_add: Vec<String>,
    /// Commands the agent was refused in this ticket's latest dispatch (Claude Code's
    /// `permission_denials`): the same command refused again in the next dispatch raises a card.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_denied: Vec<String>,
    /// What the harnesses reported as cost for this ticket's dispatches, in millionths of a
    /// dollar: the sum of the `usage` events of the ticket (those are capped in the run state,
    /// this total is not).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub cost_micro_usd: u64,
    /// The promotion this ticket carries: its agent steps run on at least this rung of their
    /// ladder from now on (see [`crate::escalation`]). Starts empty with every ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion: Option<crate::escalation::TicketPromotion>,
    /// The last failure of a commands step and how often in a row it came back the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_failure: Option<crate::escalation::GateFailureRecord>,
    /// The promotion a trigger asks for while its card waits for a person (escalation kind
    /// `promotion`): Approve puts it on the ticket, Decline drops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_promotion: Option<crate::escalation::TicketPromotion>,
    /// Triggers a person declined for this ticket; they do not ask again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub declined_promotions: Vec<String>,
    /// Every run of a step of this ticket, oldest first (see [`StepRun`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<StepRun>,
    /// Runs before this index of `runs` no longer count toward a failure streak: a person
    /// answered since.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub streak_from: usize,
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

/// One run of a step of a ticket: what the spiral and promotion cards, ticket Details and
/// `prism status <ticket>` list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepRun {
    pub state_id: String,
    /// The how-manyth run of this step for the ticket (from 1).
    pub round: u32,
    /// The model that ran it; `commands` for a commands step.
    pub model: String,
    /// `passed` or `failed` for a commands step; the signal (`advance`, `regress`, ...) or
    /// `error` for an agent.
    pub result: String,
    /// The command that failed (a commands step).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// The file with the run's full output, relative to the workspace, when one was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
    /// The step failed in this run: it sent the ticket back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
}

impl TicketRunState {
    /// Record a run of `run.state_id` (its round is counted here); returns the round.
    pub(crate) fn push_run(&mut self, mut run: StepRun) -> u32 {
        run.round = self
            .runs
            .iter()
            .filter(|r| r.state_id == run.state_id)
            .count() as u32
            + 1;
        let round = run.round;
        self.runs.push(run);
        round
    }

    /// The failed runs of `state_id` in a row, oldest first: since the step last passed and
    /// since a person last answered. A run that neither passed nor failed (a harness retry)
    /// does not break the row.
    pub fn failure_streak(&self, state_id: &str) -> Vec<&StepRun> {
        let from = self.streak_from.min(self.runs.len());
        let mut streak: Vec<&StepRun> = self.runs[from..]
            .iter()
            .rev()
            .filter(|r| r.state_id == state_id)
            .take_while(|r| r.failed || !matches!(r.result.as_str(), "advance" | "passed"))
            .filter(|r| r.failed)
            .collect();
        streak.reverse();
        streak
    }
}

/// The root of the lineage `subject` belongs to (itself when it was never split from anything).
pub(crate) fn lineage_root_of(rs: &RunState, subject: &str) -> String {
    rs.lineage_root
        .get(subject)
        .cloned()
        .unwrap_or_else(|| subject.to_string())
}

/// A human resolved `subject`: its lineage may use the planner again.
fn forget_lineage(rs: &mut RunState, subject: &str) {
    let root = lineage_root_of(rs, subject);
    rs.lineage_interventions.remove(&root);
}

/// The ticket's assigned model with aliases resolved (a `harness:` prefix is not part of it).
fn ticket_model(config: &PrismConfig, ticket: &Ticket) -> String {
    config.resolve_model_alias(split_harness_model(&ticket.model_assignment.model).1)
}

/// Fresh run state for `ticket`: the configured implementation machine positioned at the
/// ticket's `implementation_state` (or its first state when that ID is unknown).
pub fn new_ticket_run_state(
    ticket: &Ticket,
    config: &PrismConfig,
) -> Result<TicketRunState, RunnerError> {
    let machine = config.state_machines.flow(ticket.flow.as_deref());
    let mut sm = StateMachine::new(
        MachineKind::Implementation,
        machine.policy,
        machine.states.clone(),
    )?;
    if let Ok(idx) = sm.index_of(&ticket.implementation_state) {
        sm.current_index = idx;
    }
    Ok(TicketRunState {
        ticket_id: ticket.id.clone(),
        status: ticket.status,
        state_machine: sm,
        resolved_model: ticket_model(config, ticket),
        worktree_branch: ticket.worktree_branch.clone(),
        worktree_path: None,
        context_tokens: ticket.model_assignment.context_tokens,
        attempts: 0,
        escalation: None,
        pending_resolution_note: None,
        last_command_logs: Vec::new(),
        merge_gate_failures: 0,
        qa_rounds: 0,
        last_implement_summary: None,
        sessions: HashMap::new(),
        fail_rounds: HashMap::new(),
        repair_return: HashMap::new(),
        gate_decision: None,
        awaiting_approval: None,
        waiting_for_usage: None,
        conflict_rework: false,
        missing_prerequisites: Vec::new(),
        setup_commands_add: Vec::new(),
        last_denied: Vec::new(),
        waiting_for_base: None,
        awaiting_request: None,
        scope_guard_hits: 0,
        host_retry: None,
        quiet_retry: None,
        setup_generation: 0,
        sync_base: false,
        cost_micro_usd: 0,
        promotion: None,
        gate_failure: None,
        pending_promotion: None,
        declined_promotions: Vec::new(),
        runs: Vec::new(),
        streak_from: 0,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunState {
    pub run_id: String,
    pub status: RunStatus,
    pub dag_path: String,
    pub domain_profile: String,
    pub max_parallel: usize,
    pub integration_branch: String,
    pub started_at_epoch_secs: u64,
    pub updated_at_epoch_secs: u64,
    pub pause_requested: bool,
    pub tickets: HashMap<String, TicketRunState>,
    #[serde(default)]
    pub milestones_completed: Vec<String>,
    #[serde(default)]
    pub events: Vec<RunEvent>,
    /// Milestone Vision E2E failures awaiting the autonomous planner (it adds fix tickets).
    #[serde(default)]
    pub pending_milestone_replans: Vec<MilestoneReplan>,
    /// Planner interventions so far, keyed by ticket ID or `milestone:<id>`.
    #[serde(default)]
    pub replan_attempts: HashMap<String, u32>,
    /// Planner passes spent on a subject that gets exactly one (an environment problem or a
    /// decision), counted apart from `replan_attempts`: a ticket a planner created starts with
    /// part of its allowance spent, and that must not take away its one pass.
    #[serde(default)]
    pub restricted_passes: HashMap<String, u32>,
    /// Ticket created by a planner split or `add_tickets` -> the original subject its lineage
    /// started from (see `[runner].max_replans_per_lineage`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub lineage_root: HashMap<String, String>,
    /// Planner interventions spent per lineage root.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub lineage_interventions: HashMap<String, u32>,
    /// Promotions to a stronger model spent per lineage root (see `[escalation]`); a ticket and
    /// the tickets the planner splits from it share the count.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub lineage_promotions: HashMap<String, u32>,
    /// Plans of the planner that were rejected, by subject (ticket ID): planner churn, one of the
    /// triggers of model escalation.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub rejected_plans: HashMap<String, u32>,
    /// Token usage summed per resolved model ID.
    #[serde(default)]
    pub usage_by_model: HashMap<String, TokenUsage>,
    /// Token usage summed per state role (`test_author`, `implement`, `qa`, `milestone_e2e`,
    /// `planner`; `other` for states without a role).
    #[serde(default)]
    pub usage_by_role: HashMap<String, TokenUsage>,
    /// Subjects (ticket ID or `milestone:<id>`) the autonomous planner handed to a human or gave
    /// up on, with the reason. The planner never touches them again until a human resolves them.
    #[serde(default)]
    pub needs_human: HashMap<String, String>,
    /// Why the planner's last plan for a subject was rejected; fed back on its next attempt.
    #[serde(default)]
    pub planner_feedback: HashMap<String, String>,
    /// The plan (JSON) whose rejection is in `planner_feedback`, when the plan itself parsed:
    /// the next attempt is asked to correct only the rejected part of it.
    #[serde(default)]
    pub planner_rejected_plan: HashMap<String, String>,
    /// Token usage summed per harness that actually ran the dispatches.
    #[serde(default)]
    pub usage_by_harness: HashMap<String, TokenUsage>,
    /// Token usage of the dispatches that ran on a fallback pair.
    #[serde(default)]
    pub usage_on_fallback: TokenUsage,
    /// Agent pairs that are out of usage right now, and the work waiting for each.
    #[serde(default)]
    pub waiting_for_usage: Vec<UsageWait>,
    /// Commands that fail on the integration branch itself, by command, with the tickets waiting
    /// for the branch to be fixed (see [`BaseBroken`]).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub base_broken: std::collections::BTreeMap<String, BaseBroken>,
    /// Counts the times the planner added setup commands to the plan; worktrees prepared before
    /// the latest one lack the fix (see [`TicketRunState::setup_generation`]).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub setup_generation: u32,
    /// Open requests for a person (an environment problem or a decision), by subject; every
    /// ticket with the same cause waits on the same one (see [`HumanRequest`]).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub human_requests: std::collections::BTreeMap<String, HumanRequest>,
    /// Cards about add-on packs (new or changed and not approved, or failing); the app lists them
    /// in Needs you. Keyed by pack id, rebuilt at every run start.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pack_alerts: std::collections::BTreeMap<String, crate::pack_run::PackAlert>,
    /// What was tried and which options the planner offered, by subject, for the request.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub human_hints: std::collections::BTreeMap<String, HumanHint>,
    /// Decisions PRISM applied itself (`[runner].auto_decide`), open to a person's override.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_decisions: Vec<AutoDecision>,
    /// Reviews of the high-stakes reviewer held for the planner, by planner subject
    /// (`review:<ticket or milestone:id>`); the reviewed ticket or milestone waits (see
    /// [`ReviewHold`]).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub reviews: std::collections::BTreeMap<String, ReviewHold>,
    /// The rounds of findings the high-stakes reviewer sent to the planner, by planner subject
    /// (see [`ReviewRound`]); bounded by `[runner].max_review_rounds_per_milestone`. Cleared when
    /// a person resolves the subject.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub review_rounds: std::collections::BTreeMap<String, Vec<ReviewRound>>,
    /// The release-acceptance stage after the final milestone (see [`AcceptanceState`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<AcceptanceState>,
    /// Prerequisites of the plan that were missing when the run last started.
    #[serde(default)]
    pub missing_prerequisites: Vec<String>,
    /// Fingerprint of the configuration of the last dispatch; a `run_config` event is recorded
    /// whenever it changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_config_fingerprint: Option<String>,
    /// Every configuration fingerprint already described by a `run_config` event in this run, so
    /// roles that alternate (implement, review, implement) do not repeat the same file map.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen_config_fingerprints: Vec<String>,
    /// Tickets whose agent is running right now (in this process only; never persisted).
    #[serde(skip)]
    pub dispatching: HashSet<String>,
    /// True when the last run ended because PRISM was told to stop at once (SIGTERM/SIGINT); its
    /// interrupted steps are requeued. Cleared when a run starts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// A spending cap for this run only (`prism run --max-usd`): `-1` = unlimited, positive =
    /// USD. It takes the place of `[runner] max_run_usd` until a person sets the cap again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_run_usd_override: Option<f64>,
    /// Agent steps running right now, persisted so `prism status`, `prism stop` and the desktop
    /// app (other processes) can show them. Empty whenever no run is active.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_steps: Vec<ActiveStep>,
    /// Tickets handed to a worker right now (in this process only; never persisted). The
    /// planner never changes one of them while it runs.
    #[serde(skip)]
    pub in_flight: HashSet<String>,
}

/// What an [`ActiveStep`] is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveStepKind {
    /// An agent is working.
    #[default]
    Agent,
    /// PRISM itself runs a deterministic step (required commands, merge gate, setup, scaffold,
    /// milestone check commands).
    Command,
}

/// One step in flight (see [`RunState::active_steps`]): an agent step, or a deterministic
/// command step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveStep {
    /// The ticket, or `milestone:<id>` for a milestone check (`planner:<subject>` for the planner).
    pub ticket_id: String,
    /// The state of an agent step; the kind of check for a command step ("merge gate", ...).
    pub state_id: String,
    /// `harness / model` running it (`PRISM` for a command step).
    pub agent: String,
    pub since_epoch_secs: u64,
    #[serde(default)]
    pub kind: ActiveStepKind,
    /// The command a command step is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The command is queued for a heavy-command slot (`[runner] max_parallel_heavy`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub waiting_for_heavy: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl ActiveStep {
    /// An agent step.
    pub fn agent(ticket_id: &str, state_id: &str, agent: &str, since_epoch_secs: u64) -> Self {
        Self {
            ticket_id: ticket_id.to_string(),
            state_id: state_id.to_string(),
            agent: agent.to_string(),
            since_epoch_secs,
            kind: ActiveStepKind::Agent,
            command: None,
            waiting_for_heavy: false,
        }
    }

    /// A deterministic step PRISM runs itself.
    pub fn command(subject: &str, label: &str, command: Option<&str>) -> Self {
        Self {
            ticket_id: subject.to_string(),
            state_id: label.to_string(),
            agent: "PRISM".to_string(),
            since_epoch_secs: now_epoch_secs(),
            kind: ActiveStepKind::Command,
            command: command.map(str::to_string),
            waiting_for_heavy: false,
        }
    }
}

/// Lists a step as active for as long as it lives (removed on drop, panics included).
struct ActiveStepGuard<'a> {
    workspace_root: &'a Path,
    state_lock: &'a Mutex<(RunState, TicketDag)>,
    subject: String,
}

impl<'a> ActiveStepGuard<'a> {
    fn begin(
        workspace_root: &'a Path,
        state_lock: &'a Mutex<(RunState, TicketDag)>,
        step: ActiveStep,
    ) -> Self {
        let subject = step.ticket_id.clone();
        let mut guard = lock_state(state_lock);
        guard.0.active_steps.retain(|a| a.ticket_id != subject);
        guard.0.active_steps.push(step);
        let _ = save_run_state(workspace_root, &guard.0);
        drop(guard);
        Self {
            workspace_root,
            state_lock,
            subject,
        }
    }
}

impl Drop for ActiveStepGuard<'_> {
    fn drop(&mut self) {
        let mut guard = lock_state(self.state_lock);
        guard.0.active_steps.retain(|a| a.ticket_id != self.subject);
        let _ = save_run_state(self.workspace_root, &guard.0);
    }
}

/// Runs the deterministic commands of one subject, listing each as an active step while it runs.
struct CommandTracker<'a> {
    workspace_root: &'a Path,
    state_lock: &'a Mutex<(RunState, TicketDag)>,
    subject: String,
    label: &'a str,
}

impl CommandTracker<'_> {
    /// Runs `command`; output longer than the tail kept in the log goes in full to
    /// `.prism/state/logs/<subject>/<label>-<n>.log` (`log_file`).
    fn run<C: CommandRunner + ?Sized>(
        &self,
        runner: &C,
        command: &str,
        dir: &Path,
    ) -> CommandExecutionLog {
        let mut log = self.run_command(runner, command, dir);
        log.tool_logs = files_written(dir, &crate::cmdspec::logs_of(command));
        let full = format!("{}\n{}", log.stdout, log.stderr);
        if full.trim().lines().count() > OUTPUT_TAIL_LINES {
            if let Some(file) = save_log(self.workspace_root, &self.subject, self.label, "", &full)
            {
                log.stdout = last_lines(&log.stdout, OUTPUT_TAIL_LINES);
                log.stderr = last_lines(&log.stderr, OUTPUT_TAIL_LINES);
                log.log_file = Some(file.display().to_string());
            }
        }
        log
    }

    fn run_command<C: CommandRunner + ?Sized>(
        &self,
        runner: &C,
        command: &str,
        dir: &Path,
    ) -> CommandExecutionLog {
        let _active = ActiveStepGuard::begin(
            self.workspace_root,
            self.state_lock,
            ActiveStep::command(&self.subject, self.label, Some(command)),
        );
        let heavy = crate::heavy::global();
        let quiet = heavy.take_quiet(&self.subject, crate::cmdspec::command_of(command));
        if !quiet && !heavy.is_heavy(command) {
            return run_entry(runner, command, dir);
        }
        // A heavy command queues for a heavy slot; a quiet retry waits for the machine to be idle.
        let mut on_wait = || self.mark_waiting(true);
        let permit = if quiet {
            heavy.acquire_quiet(&shutdown_requested, &mut on_wait)
        } else {
            heavy.acquire(&shutdown_requested, &mut on_wait)
        };
        let Some(_permit) = permit else {
            return CommandExecutionLog {
                command: crate::cmdspec::command_of(command).to_string(),
                exit_code: None,
                success: false,
                stdout: String::new(),
                stderr: "interrupted while waiting for a heavy-command slot".to_string(),
                timed_out_after_secs: None,
                log_file: None,
                tool_logs: Vec::new(),
            };
        };
        self.mark_waiting(false);
        run_entry(runner, command, dir)
    }

    /// Show (or clear) "waiting for a heavy-command slot" on this command's active step.
    fn mark_waiting(&self, waiting: bool) {
        let mut guard = lock_state(self.state_lock);
        if let Some(step) = guard
            .0
            .active_steps
            .iter_mut()
            .find(|a| a.ticket_id == self.subject)
        {
            step.waiting_for_heavy = waiting;
            if !waiting {
                step.since_epoch_secs = now_epoch_secs();
            }
        }
        let _ = save_run_state(self.workspace_root, &guard.0);
    }
}

/// Apply `[runner]` heavy-command settings to this process.
fn configure_heavy(config: &PrismConfig) {
    let r = config.runner_config();
    crate::heavy::global().configure(
        r.max_parallel_heavy,
        &r.heavy_commands,
        Duration::from_secs(r.quiet_wait_secs),
    );
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneReplan {
    pub milestone_id: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct RunnerOptions {
    pub dag_path: Option<PathBuf>,
    pub config_path: Option<PathBuf>,
    pub max_parallel: usize,
    pub pause_flag: Option<Arc<AtomicBool>>,
    /// One-off spending cap for this run (`-1` = unlimited, positive = USD); kept in the run
    /// state. `None` keeps whatever the run already has, else `[runner] max_run_usd`.
    pub max_run_usd: Option<f64>,
}

impl Default for RunnerOptions {
    fn default() -> Self {
        Self {
            dag_path: None,
            config_path: None,
            max_parallel: 2,
            pause_flag: None,
            max_run_usd: None,
        }
    }
}

#[derive(Debug, Error)]
pub enum RunnerError {
    #[error("{0}")]
    Config(#[from] ConfigError),
    #[error("{0}")]
    DagLoad(#[from] DagLoadError),
    #[error("DAG validation failed: {0}")]
    DagValidation(#[from] DagError),
    #[error("state machine error: {0}")]
    StateMachine(#[from] StateMachineError),
    #[error("worktree error: {0}")]
    Worktree(#[from] WorktreeError),
    #[error("harness error: {0}")]
    Harness(#[from] HarnessError),
    #[error("stand-up review error: {0}")]
    Standup(#[from] StandupError),
    #[error("git command `{command}` failed: {stderr}")]
    Git { command: String, stderr: String },
    #[error("state persistence IO error at '{path}': {source}")]
    StateIo {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("state persistence JSON error at '{path}': {source}")]
    StateJson {
        path: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("unknown ticket '{0}' in run state")]
    UnknownTicket(String),
    #[error("max_parallel must be at least 1")]
    InvalidMaxParallel,
    #[error("another PRISM run is already active for this workspace (pid {pid})")]
    AlreadyRunning { pid: u32 },
    #[error("{0}")]
    TicketAction(String),
    #[error("{0}")]
    InvalidRunCap(String),
}

/// Deterministic boundary for executing state `required_commands` (tests/linters).
pub trait CommandRunner: Send + Sync {
    fn run_command(&self, command: &str, working_dir: &Path) -> CommandExecutionLog;

    /// Run with a time limit of `timeout_secs` instead of the default (`None`: the default).
    /// Runners that have no time limit of their own just run the command.
    fn run_command_with_timeout(
        &self,
        command: &str,
        working_dir: &Path,
        timeout_secs: Option<u64>,
    ) -> CommandExecutionLog {
        let _ = timeout_secs;
        self.run_command(command, working_dir)
    }
}

/// Run one entry of a command list (see [`crate::cmdspec`]): the optional per-command time limit
/// is split off, and the log names the plain command.
pub fn run_entry<C: CommandRunner + ?Sized>(
    runner: &C,
    entry: &str,
    working_dir: &Path,
) -> CommandExecutionLog {
    let (timeout, command) = crate::cmdspec::parse(entry);
    match timeout {
        Some(_) => runner.run_command_with_timeout(command, working_dir, timeout),
        None => runner.run_command(command, working_dir),
    }
}

/// Default shell command runner executing commands via `sh -c` (or `cmd /C` on Windows).
#[derive(Debug, Default, Clone)]
pub struct ShellCommandRunner;

impl CommandRunner for ShellCommandRunner {
    fn run_command(&self, command: &str, working_dir: &Path) -> CommandExecutionLog {
        self.run_command_with_timeout(command, working_dir, None)
    }

    fn run_command_with_timeout(
        &self,
        command: &str,
        working_dir: &Path,
        timeout_secs: Option<u64>,
    ) -> CommandExecutionLog {
        #[cfg(unix)]
        let mut cmd = {
            let mut c = crate::process_util::command("sh");
            c.args(["-c", command]).current_dir(working_dir);
            c
        };
        #[cfg(windows)]
        let mut cmd = {
            let mut c = crate::process_util::command("cmd");
            c.args(["/C", command]).current_dir(working_dir);
            c
        };

        for (key, value) in crate::process_util::ticket_env() {
            cmd.env(key, value);
        }
        let timeout = match timeout_secs.filter(|s| *s > 0) {
            Some(secs) => std::time::Duration::from_secs(secs),
            None => crate::process_util::command_timeout(),
        };
        match crate::process_util::run_command_isolated(&mut cmd, Some(timeout), None) {
            Ok(out) => {
                let exit_code = out.exit_code();
                let success = out.success();
                let raw_stderr = if out.timed_out {
                    format!(
                        "command `{command}` timed out after {}s and its process group was terminated\n{}",
                        timeout.as_secs(),
                        out.stderr
                    )
                } else {
                    out.stderr
                };
                CommandExecutionLog {
                    command: command.to_string(),
                    exit_code,
                    success,
                    stdout: end_of(&out.stdout, COMMAND_OUTPUT_CAP).to_string(),
                    stderr: end_of(&raw_stderr, COMMAND_OUTPUT_CAP).to_string(),
                    timed_out_after_secs: out.timed_out.then_some(timeout.as_secs()),
                    log_file: None,
                    tool_logs: Vec::new(),
                }
            }
            Err(err) => CommandExecutionLog {
                command: command.to_string(),
                exit_code: None,
                success: false,
                stdout: String::new(),
                stderr: format!("failed to spawn command: {err}"),
                timed_out_after_secs: None,
                log_file: None,
                tool_logs: Vec::new(),
            },
        }
    }
}

/// Per-subject scratch directory outside every worktree, for the temporary files and logs of an
/// agent (`$PRISM_SCRATCH`). It lives under `.prism/state/`, which is never committed.
pub fn scratch_dir_for(workspace_root: &Path, subject: &str) -> String {
    let dir = crate::scratch::folder_path(workspace_root, subject);
    let _ = std::fs::create_dir_all(&dir);
    dir.display().to_string()
}

/// At the end of a dispatch: a scratch folder over `[runner].scratch_warn_bytes` gets one board
/// note on `board_subject` (build output belongs in the worktree).
fn warn_oversized_scratch(
    workspace_root: &Path,
    config: &PrismConfig,
    scratch_subject: &str,
    board_subject: &str,
) {
    let name = crate::scratch::folder_name(scratch_subject);
    warn_oversized_dir(
        workspace_root,
        config,
        &crate::scratch::folder_path(workspace_root, scratch_subject),
        &format!(".prism/state/scratch/{name}"),
        board_subject,
    );
}

/// [`warn_oversized_scratch`] for the scratch folder at `dir`, named `label` in the note.
fn warn_oversized_dir(
    workspace_root: &Path,
    config: &PrismConfig,
    dir: &Path,
    label: &str,
    board_subject: &str,
) {
    let warn = config.runner_config().scratch_warn_bytes;
    let Some(size) = crate::scratch::oversized_dir(dir, warn) else {
        return;
    };
    let already = read_board(workspace_root)
        .unwrap_or_default()
        .iter()
        .any(|e| e.subject == board_subject && e.meta_str("outcome") == Some("scratch_oversized"));
    if already {
        return;
    }
    let message = rec(
        workspace_root,
        "scratch_oversized",
        &[
            ("folder", label.to_string()),
            ("size", crate::scratch::human_bytes(size)),
            ("limit", crate::scratch::human_bytes(warn)),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            board_subject,
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            message,
        )
        .meta("outcome", "scratch_oversized")
        .meta("scratch_bytes", size),
    );
}

/// The subject is finished: keep the small residue of its scratch folder and delete the rest.
fn finish_scratch(workspace_root: &Path, config: &PrismConfig, scratch_subject: &str) {
    crate::scratch::finish(
        workspace_root,
        &crate::scratch::folder_name(scratch_subject),
        config.runner_config().scratch_keep_bytes,
        false,
    );
}

/// Ends a subject's scratch folder when dropped, on every exit path: warns when it grew too
/// large, then (unless [`ScratchGuard::keep`] was called) finishes it.
struct ScratchGuard<'a> {
    workspace_root: &'a Path,
    config: &'a PrismConfig,
    scratch_subject: String,
    board_subject: String,
    finish: bool,
}

impl<'a> ScratchGuard<'a> {
    fn new(
        workspace_root: &'a Path,
        config: &'a PrismConfig,
        scratch_subject: String,
        board_subject: String,
        finish: bool,
    ) -> Self {
        Self {
            workspace_root,
            config,
            scratch_subject,
            board_subject,
            finish,
        }
    }
}

impl Drop for ScratchGuard<'_> {
    fn drop(&mut self) {
        warn_oversized_scratch(
            self.workspace_root,
            self.config,
            &self.scratch_subject,
            &self.board_subject,
        );
        if self.finish {
            finish_scratch(self.workspace_root, self.config, &self.scratch_subject);
        }
    }
}

/// Scratch folders of subjects that are still being worked on: tickets that are not finished,
/// and (the run cannot tell which) every milestone and planner folder.
fn active_scratch_folders(workspace_root: &Path) -> std::collections::HashSet<String> {
    let mut active = std::collections::HashSet::new();
    if let Ok(Some(rs)) = load_run_state(workspace_root) {
        for (id, ts) in &rs.tickets {
            if !ts.status.is_done() {
                active.insert(crate::scratch::folder_name(id));
            }
        }
    }
    active
}

/// What [`clean_scratch`] did.
pub struct CleanReport {
    pub sweep: crate::scratch::SweepReport,
    /// A run was active: folders of unfinished tickets, milestones and planner subjects, and
    /// detached checkouts, were left alone.
    pub run_active: Option<u32>,
}

/// Apply the scratch rule to every leftover: each folder in `.prism/state/scratch/` keeps its
/// small residue in the archive and is deleted, and detached checkouts (`basecheck-*`,
/// `milestone-e2e-*`, `planner-*`) left behind by crashes are removed. While a run is active
/// (another process) the folders of unfinished tickets, every milestone and planner folder, and
/// the checkouts are not touched. With `dry_run` nothing changes.
pub fn clean_scratch(
    workspace_root: &Path,
    config: &PrismConfig,
    dag: Option<&TicketDag>,
    dry_run: bool,
    at_run_start: bool,
) -> CleanReport {
    // At the start of a run this process holds the run lock itself: nothing else is active.
    let run_active = if at_run_start {
        None
    } else {
        crate::run_control::active_run_pid(workspace_root)
    };
    let keep = config.runner_config().scratch_keep_bytes;
    let active = if run_active.is_some() {
        active_scratch_folders(workspace_root)
    } else {
        Default::default()
    };
    // At run start a ticket that is not finished may resume (pause/resume, crash recovery) and its
    // agent may still need its logs, so its folder is kept. An explicit `prism clean` with no run
    // active may clear it.
    let unfinished: HashSet<String> = dag
        .map(|d| {
            d.tickets
                .iter()
                .filter(|t| !t.status.is_done())
                .map(|t| t.id.clone())
                .collect()
        })
        .unwrap_or_default();
    let protected = |name: &str| {
        (at_run_start && unfinished.contains(name))
            || (run_active.is_some()
                && (active.contains(name)
                    || name.starts_with("milestone-")
                    || name.starts_with("planner-")))
    };
    let mut sweep = crate::scratch::sweep_folders(workspace_root, keep, &protected, dry_run);
    if run_active.is_none() {
        let mgr = WorktreeManager::new(workspace_root, &config.git.worktree_root);
        if let Ok(entries) = std::fs::read_dir(mgr.worktree_root()) {
            let mut names: Vec<(String, PathBuf)> = entries
                .flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .collect();
            names.sort();
            for (name, path) in names {
                let leftover = ["basecheck-", "milestone-e2e-", "planner-"]
                    .iter()
                    .any(|p| name.starts_with(p))
                    && !dag.is_some_and(|d| d.tickets.iter().any(|t| t.id == name));
                if leftover && path.is_dir() {
                    if !dry_run {
                        cleanup_milestone_checkout(workspace_root, &path);
                    }
                    sweep.checkouts.push(name);
                }
            }
        }
    }
    CleanReport { sweep, run_active }
}

/// Most of one command's stdout, and of its stderr, kept in memory (the end) and in its log file.
const COMMAND_OUTPUT_CAP: usize = 20 * 1024 * 1024;

/// Lines of a command's output kept in prompts, the thread and the run state.
const OUTPUT_TAIL_LINES: usize = 40;

/// Keep the END of command output: build and test tools print the real error last.
fn tail_output(s: &str, max_len: usize) -> String {
    let trimmed = s.trim();
    if trimmed.len() <= max_len {
        return trimmed.to_string();
    }
    format!("(truncated)…{}", end_of(trimmed, max_len))
}

/// The last `max_len` bytes of `s`, from a character boundary.
fn end_of(s: &str, max_len: usize) -> &str {
    let mut start = s.len().saturating_sub(max_len);
    while !s.is_char_boundary(start) && start < s.len() {
        start += 1;
    }
    &s[start..]
}

/// Save `text` as `.prism/state/logs/<subject>/<stem>-<n><suffix>.log`, `n` one more than the
/// files of that name already there. Returns the file, or `None` when it could not be written.
fn save_log(
    workspace_root: &Path,
    subject: &str,
    stem: &str,
    suffix: &str,
    text: &str,
) -> Option<PathBuf> {
    let folder = workspace_root
        .join(".prism/state/logs")
        .join(crate::scratch::folder_name(subject));
    let name = crate::scratch::folder_name(stem);
    let (head, tail) = (format!("{name}-"), format!("{suffix}.log"));
    let number = std::fs::read_dir(&folder)
        .map(|d| {
            d.flatten()
                .filter(|e| {
                    let file = e.file_name().to_string_lossy().to_string();
                    file.strip_prefix(&head)
                        .and_then(|rest| rest.strip_suffix(&tail))
                        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                })
                .count()
        })
        .unwrap_or(0)
        + 1;
    let file = folder.join(format!("{head}{number}{tail}"));
    (std::fs::create_dir_all(&folder).is_ok() && std::fs::write(&file, text).is_ok())
        .then_some(file)
}

/// What one dispatch printed: its stdout and stderr, or what the error kept of them.
fn agent_output_text(invoked: &Result<HarnessOutput, HarnessError>) -> String {
    let (stdout, stderr) = match invoked {
        Ok(out) => (out.stdout.as_str(), out.stderr.as_str()),
        Err(HarnessError::NonZeroExit { stdout, stderr, .. }) => (stdout.as_str(), stderr.as_str()),
        Err(HarnessError::MissingSignal { stdout }) => (stdout.as_str(), ""),
        Err(HarnessError::InvalidSignal { raw, .. }) => (raw.as_str(), ""),
        Err(err) => return err.to_string(),
    };
    if stderr.trim().is_empty() {
        stdout.to_string()
    } else {
        format!("{stdout}\n--- stderr ---\n{stderr}")
    }
}

/// `path` relative to the workspace, with forward slashes (unchanged when it is outside).
fn workspace_relative(workspace_root: &Path, path: &str) -> String {
    Path::new(path)
        .strip_prefix(workspace_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string())
}

/// The last `n` lines of `s` (all of it when it is shorter).
fn last_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.trim().lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// The existing files under `dir` (relative, forward slashes) that match a `logs` path or glob of
/// a command: logs its tool wrote itself. Paths only, at most 20; build folders are not searched.
fn files_written(dir: &Path, patterns: &[&str]) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, depth: usize, patterns: &[&str], found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if !is_dir
                && patterns
                    .iter()
                    .any(|p| crate::real_app::glob_matches(p, &rel))
            {
                found.push(rel);
            } else if is_dir
                && depth < 6
                && !matches!(
                    entry.file_name().to_string_lossy().as_ref(),
                    ".git" | "node_modules" | "target"
                )
            {
                walk(root, &path, depth + 1, patterns, found);
            }
        }
    }
    let mut found = Vec::new();
    if !patterns.is_empty() {
        walk(dir, dir, 0, patterns, &mut found);
    }
    found.sort();
    found.truncate(20);
    found
}

/// What a prompt or the thread shows of a command's output: its last lines and, when the full
/// output was saved, one line naming the file.
fn command_output_note(workspace_root: &Path, log: &CommandExecutionLog) -> String {
    let tail = last_lines(
        &format!("{}\n{}", log.stdout, log.stderr),
        OUTPUT_TAIL_LINES,
    );
    let key = match (&log.log_file, log.tool_logs.is_empty()) {
        (Some(_), true) => "full_output_note",
        (Some(_), false) => "full_output_and_logs_note",
        (None, false) => "tool_logs_note",
        (None, true) => return tail,
    };
    let note = rec(
        workspace_root,
        key,
        &[
            ("file", log.log_file.clone().unwrap_or_default()),
            ("logs", log.tool_logs.join(", ")),
        ],
    );
    format!("{tail}\n{note}")
}

/// Lock and manifest files whose change means the installed dependencies are out of date.
const DEPENDENCY_MANIFESTS: &[&str] = &[
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "Cargo.lock",
    "uv.lock",
    "poetry.lock",
    "package.json",
    "Cargo.toml",
];

/// Which of `files` (repository-relative paths) are dependency lock or manifest files, at any
/// depth (`requirements*.txt` included).
fn changed_dependency_files<'a>(files: impl Iterator<Item = &'a str>) -> Vec<String> {
    files
        .map(str::trim)
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            DEPENDENCY_MANIFESTS.contains(&name)
                || (name.starts_with("requirements") && name.ends_with(".txt"))
        })
        .map(str::to_string)
        .collect()
}

/// Commands for the post-merge gate: `[git].merge_gate_commands`, else the QA-role state's required commands.
fn merge_gate_commands(config: &PrismConfig) -> Vec<String> {
    if !config.git.merge_gate_commands.is_empty() {
        return config.git.merge_gate_commands.clone();
    }
    config
        .state_machines
        .implementation
        .states
        .iter()
        .find(|s| !s.is_milestone_scope() && s.is_merge_gate())
        .map(|s| s.required_commands.clone())
        .unwrap_or_default()
}

/// A heavy required command of the merge-gate state that the merge gate runs again anyway
/// (`[runner] dedupe_gate_commands`): the QA step leaves it to the gate, so a heavy suite runs
/// once per ticket. The gate runs on the would-be integration result, so it is the stronger check.
fn deferred_to_merge_gate(config: &PrismConfig, state: &StateDefinition, entry: &str) -> bool {
    if !config.runner_config().dedupe_gate_commands
        || !state.is_merge_gate()
        || state.is_milestone_scope()
        || !crate::heavy::global().is_heavy(entry)
    {
        return false;
    }
    let plain = crate::cmdspec::command_of(entry).trim();
    merge_gate_commands(config)
        .iter()
        .any(|g| crate::cmdspec::command_of(g).trim() == plain)
}

/// Name of PRISM's own end-to-end lint in gate logs (it is not a shell command).
pub const E2E_LINT_COMMAND: &str = "prism e2e-lint";
/// The variables gate and step commands get for a ticket: `PRISM_TICKET_ID`, `PRISM_FLOW` (empty
/// for the default flow), `PRISM_DOMAIN` (empty without one) and `PRISM_OWNED_PATHS` (one path per
/// line). Environment variables sidestep every shell's quoting.
pub fn ticket_env_vars(ticket: &Ticket) -> Vec<(String, String)> {
    let mut vars = vec![
        ("PRISM_TICKET_ID".into(), ticket.id.clone()),
        ("PRISM_FLOW".into(), ticket.flow.clone().unwrap_or_default()),
        (
            "PRISM_DOMAIN".into(),
            ticket.domain.clone().unwrap_or_default(),
        ),
        ("PRISM_OWNED_PATHS".into(), ticket.owned_paths.join("\n")),
    ];
    // `prism pack run ...` in a gate command must find the `prism` program: its folder goes first
    // on PATH (nothing changes when `prism` already is where this process runs from).
    let bin = crate::nav::prism_binary();
    if bin.is_file() {
        if let Some(dir) = bin.parent() {
            let mut paths = vec![dir.to_path_buf()];
            if let Some(existing) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                vars.push(("PATH".into(), joined.to_string_lossy().into_owned()));
            }
        }
    }
    vars
}

/// Name of a pack's inline-suppression lint in gate logs (PRISM's own check, not a command).
pub const PACK_GATE_LINT_COMMAND: &str = "prism pack-gate-lint";

/// The pack's gate lint: a failing log when a file the ticket owns and changed carries one of the
/// texts the pack of its domain forbids. `None` for a ticket without a domain or pack.
fn pack_gate_lint_log(
    workspace_root: &Path,
    root: &Path,
    ticket: &Ticket,
    touched: Option<&[String]>,
) -> Option<CommandExecutionLog> {
    let pack = ticket
        .domain
        .as_deref()
        .filter(|d| crate::pack_run::in_run(d))?;
    let (patterns, globs) = crate::pack_run::gate_lint(pack);
    let found =
        crate::pack_run::gate_lint_findings(root, &ticket.owned_paths, touched, &patterns, &globs);
    if found.is_empty() {
        return None;
    }
    let shown: Vec<String> = found
        .iter()
        .take(20)
        .map(|(file, line, pattern)| format!("{file}:{line} has `{pattern}`"))
        .collect();
    let mut text = rec(
        workspace_root,
        "pack_gate_lint_failed",
        &[("pack", pack.to_string()), ("findings", shown.join("; "))],
    );
    if found.len() > shown.len() {
        text.push_str(&format!(" (and {} more)", found.len() - shown.len()));
    }
    Some(CommandExecutionLog {
        command: PACK_GATE_LINT_COMMAND.to_string(),
        exit_code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: text,
        timed_out_after_secs: None,
        log_file: None,
        tool_logs: Vec::new(),
    })
}

/// Cards a pack raised during a call (new approval, three failures) go into the run state, where
/// the app shows them.
fn adopt_pack_alerts(state_lock: &Mutex<(RunState, TicketDag)>) {
    let alerts = crate::pack_run::take_alerts();
    if alerts.is_empty() {
        return;
    }
    let mut guard = lock_state(state_lock);
    for alert in alerts {
        guard.0.pack_alerts.insert(alert.pack.clone(), alert);
    }
}

/// Command name of the write-boundary check in a gate log (it is PRISM's own check, not a command).
pub const WRITE_BOUNDARY_COMMAND: &str = "prism write-boundary";

/// The globs and forbidden patterns of the end-to-end lint: `[runner]` plus the plan's
/// conventions. Nothing is guessed from prose.
fn e2e_lint_settings(
    config: &PrismConfig,
    conventions: &crate::dag::Conventions,
) -> (Vec<String>, Vec<String>) {
    let runner = config.runner_config();
    let mut patterns = runner.e2e_forbidden_patterns.clone();
    for p in &conventions.e2e_forbidden_patterns {
        if !patterns.contains(p) {
            patterns.push(p.clone());
        }
    }
    let mut globs = runner.e2e_test_globs.clone();
    for g in &conventions.e2e_test_globs {
        if !globs.contains(g) {
            globs.push(g.clone());
        }
    }
    (globs, patterns)
}

/// Whether the configuration or the plan names end-to-end globs itself.
fn globs_were_configured(config: &PrismConfig, conventions: &crate::dag::Conventions) -> bool {
    config
        .runner_config()
        .e2e_test_globs
        .iter()
        .chain(conventions.e2e_test_globs.iter())
        .any(|g| !g.trim().is_empty() && !g.trim_start().starts_with('!'))
}

/// The files (relative, forward slashes) a worktree added or changed against `base`, committed or
/// not. `None` when git cannot tell (the lint then covers everything).
fn files_touched_since(worktree: &Path, base: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for args in [
        vec!["diff", "--name-only", base, "--"],
        vec!["ls-files", "--others", "--exclude-standard"],
    ] {
        let text = run_git_in(worktree, &args).ok()?;
        out.extend(
            text.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty()),
        );
    }
    Some(out)
}

/// Run the end-to-end lint over `root`; a failing log when any forbidden pattern is found. In a
/// project with a user interface a lint with no globs fails: it cannot tell what to scan.
fn e2e_lint_log(
    workspace_root: &Path,
    config: &PrismConfig,
    conventions: &crate::dag::Conventions,
    ui_app: bool,
    ticket_id: &str,
    root: &Path,
    only: Option<&[String]>,
) -> Option<CommandExecutionLog> {
    let (globs, patterns) = e2e_lint_settings(config, conventions);
    if ui_app
        && !globs
            .iter()
            .any(|g| !g.trim().is_empty() && !g.trim_start().starts_with('!'))
    {
        return Some(CommandExecutionLog {
            command: E2E_LINT_COMMAND.to_string(),
            exit_code: Some(1),
            success: false,
            stdout: String::new(),
            stderr: rec(workspace_root, "e2e_lint_no_globs", &[]),
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
        });
    }
    let patterns = crate::real_app::stand_in_patterns(root, &patterns);
    if patterns.is_empty() {
        if !ui_app {
            return None;
        }
        let note = CommandExecutionLog {
            command: E2E_LINT_COMMAND.to_string(),
            exit_code: Some(0),
            success: true,
            stdout: rec(workspace_root, "e2e_lint_no_patterns", &[]),
            stderr: String::new(),
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
        };
        post_gate(
            workspace_root,
            ticket_id,
            "merge gate",
            "e2e lint",
            &note,
            true,
            "had nothing to look for",
        );
        return None;
    }
    let mut findings = crate::real_app::lint_e2e_files(root, &globs, &patterns);
    // Pre-existing stand-ins are the acceptance stage's job; a ticket answers for what it touched.
    if let Some(only) = only {
        findings.retain(|f| only.contains(&f.file));
    }
    if findings.is_empty() {
        return None;
    }
    let shown: Vec<String> = findings
        .iter()
        .take(20)
        .map(|f| format!("{}:{} matches `{}`", f.file, f.line, f.pattern))
        .collect();
    let mut text = rec(
        workspace_root,
        "e2e_lint_failed",
        &[("findings", shown.join("; "))],
    );
    if findings.len() > shown.len() {
        text.push_str(&format!(" (and {} more)", findings.len() - shown.len()));
    }
    Some(CommandExecutionLog {
        command: E2E_LINT_COMMAND.to_string(),
        exit_code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: text,
        timed_out_after_secs: None,
        log_file: None,
        tool_logs: Vec::new(),
    })
}

/// The scope file a ticket or milestone names, ready to use; `None` without a scope or when its
/// file cannot be read (the ticket then runs as an unscoped one).
fn load_scope(workspace_root: &Path, scope_id: Option<&str>) -> Option<crate::scope::Scope> {
    crate::scope::load(workspace_root, scope_id?)
        .ok()
        .map(crate::scope::Scope::normalized)
}

/// The scope-boundary note sent to an agent (and shown on the board) for these files.
fn outside_scope_note(
    workspace_root: &Path,
    scope: &crate::scope::Scope,
    files: &[String],
) -> String {
    let shown: Vec<String> = files.iter().take(20).cloned().collect();
    let mut list = shown.join(", ");
    if files.len() > shown.len() {
        list.push_str(&format!(" (and {} more)", files.len() - shown.len()));
    }
    render_note(
        workspace_root,
        "notes/outside-scope",
        &PromptData::new()
            .set("files", list)
            .set("scope.name", scope.display_name().to_string())
            .set("change", scope.change.join(", ")),
    )
}

/// The project's setup commands, then the scope's own (`[checks].setup`), for one ticket folder
/// or milestone checkout.
fn with_scope_setup(mut commands: Vec<String>, scope: Option<&crate::scope::Scope>) -> Vec<String> {
    if let Some(scope) = scope {
        commands.extend(scope.checks.setup.iter().cloned());
    }
    commands
}

/// The scope's `{base}` and `{changed_files}` placeholders in a check command. Nothing else is
/// expanded, and a command without them is returned as it is (no Git call is made).
fn expand_scope_placeholders(
    workspace_root: &Path,
    wt_path: &Path,
    scope: Option<&crate::scope::Scope>,
    command: &str,
) -> String {
    if scope.is_none() || !(command.contains("{base}") || command.contains("{changed_files}")) {
        return command.to_string();
    }
    let integration = detect_git_branch(workspace_root).unwrap_or_else(|_| "master".into());
    let base = run_git_in(wt_path, &["merge-base", "HEAD", &integration])
        .map(|sha| sha.trim().to_string())
        .unwrap_or_else(|_| integration.clone());
    let changed = files_touched_since(wt_path, &base)
        .map(|files| {
            files
                .iter()
                .filter(|f| !f.starts_with(".prism/"))
                .map(|f| format!("'{}'", f.replace('\'', "'\\''")))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    command
        .replace("{base}", &base)
        .replace("{changed_files}", &changed)
}

/// Name of the scope boundary in a gate log (it is PRISM's own check, not a command).
pub const SCOPE_BOUNDARY_COMMAND: &str = "prism scope-boundary";

/// The scope boundary at the merge: a failing log naming the files the ticket's diff changed
/// outside its scope's `change` tier. `None` when the ticket has no scope or nothing strays.
fn scope_boundary_log(
    workspace_root: &Path,
    scope: Option<&crate::scope::Scope>,
    touched: Option<&[String]>,
) -> Option<CommandExecutionLog> {
    let scope = scope?;
    let stray = crate::scope::outside_change(scope, touched?.iter().map(String::as_str));
    if stray.is_empty() {
        return None;
    }
    Some(CommandExecutionLog {
        command: SCOPE_BOUNDARY_COMMAND.to_string(),
        exit_code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: outside_scope_note(workspace_root, scope, &stray),
        timed_out_after_secs: None,
        log_file: None,
        tool_logs: Vec::new(),
    })
}

/// The write boundary: a failing log naming the files a ticket changed outside its `owned_paths`.
/// `None` when the check is off, the ticket owns nothing in particular or nothing strays.
fn write_boundary_log(
    workspace_root: &Path,
    config: &PrismConfig,
    ticket: &Ticket,
    touched: Option<&[String]>,
) -> Option<CommandExecutionLog> {
    let touched = touched?;
    let stray = if config.runner_config().enforce_owned_paths {
        crate::dag::outside_owned_paths(&ticket.owned_paths, touched)
    } else {
        Vec::new()
    };
    if stray.is_empty() {
        return None;
    }
    let shown: Vec<String> = stray.iter().take(20).cloned().collect();
    let mut files = shown.join(", ");
    if stray.len() > shown.len() {
        files.push_str(&format!(" (and {} more)", stray.len() - shown.len()));
    }
    let text = rec(
        workspace_root,
        "write_boundary_rejected",
        &[
            ("files", files),
            ("owned", ticket.owned_paths.join(", ")),
            ("ticket_id", ticket.id.clone()),
        ],
    );
    Some(CommandExecutionLog {
        command: WRITE_BOUNDARY_COMMAND.to_string(),
        exit_code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: text,
        timed_out_after_secs: None,
        log_file: None,
        tool_logs: Vec::new(),
    })
}

/// Lock a mutex, recovering the data if another thread panicked while holding it. Run state is
/// persisted after every mutation, so continuing with the last written value is always safe.
fn lock_state<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Index of the state merge conflicts and merge-gate failures send a ticket to: the nearest
/// rework target at or before the current state, else the first one anywhere, else the state
/// before the current one.
fn rework_index(sm: &StateMachine) -> usize {
    let current = sm.current_index.min(sm.states.len().saturating_sub(1));
    (0..=current)
        .rev()
        .find(|i| sm.states[*i].is_rework_target() && !sm.states[*i].is_milestone_scope())
        .or_else(|| {
            sm.states
                .iter()
                .position(|s| s.is_rework_target() && !s.is_milestone_scope())
        })
        .unwrap_or_else(|| sm.current_index.saturating_sub(1))
}

/// ID of the state [`rework_index`] names.
fn implement_state_id(sm: &StateMachine) -> String {
    sm.states[rework_index(sm)].id.clone()
}

/// Index of the state a failure of the current state sends the ticket to (its `on_fail`, else the
/// nearest earlier rework target, else the previous state). `None` when there is nowhere else to
/// go: the same state answers its own failure.
fn failure_route_index(sm: &StateMachine, kind: StepKind) -> Option<usize> {
    let current = sm.current_index;
    fail_target_index(&sm.states, current)
        .or_else(|| {
            // An agent's `regress` without a rework target goes one state back, as it always did.
            (kind == StepKind::Agent)
                .then(|| current.checked_sub(1))
                .flatten()
        })
        .filter(|idx| *idx != current && !sm.states[*idx].is_milestone_scope())
}

/// `2026-11-30 06:50 UTC` for an epoch time (messages only).
/// `4h`, `90m`, `45s`: a wait in the unit a person reads.
pub fn format_wait_secs(secs: u64) -> String {
    if secs >= 3600 && secs.is_multiple_of(3600) {
        format!("{}h", secs / 3600)
    } else if secs >= 60 {
        format!("{}m", secs.div_ceil(60))
    } else {
        format!("{secs}s")
    }
}

pub fn format_epoch_utc(epoch_secs: u64) -> String {
    let days = (epoch_secs / 86_400) as i64;
    let secs_of_day = epoch_secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60
    )
}

/// The "until ..." part of a usage wait: the resume time when known, else the next probe.
fn usage_wait_until(workspace_root: &Path, resume_at: Option<u64>, next_probe_at: u64) -> String {
    match resume_at {
        Some(at) => rec(
            workspace_root,
            "wait_until_time",
            &[("time", format_epoch_utc(at))],
        ),
        None => rec(
            workspace_root,
            "wait_until_unknown",
            &[("next_check", format_epoch_utc(next_probe_at))],
        ),
    }
}

/// True when a failed harness's output carries one of [`PROVIDER_UNAVAILABLE_MARKERS`].
pub fn is_provider_unavailable(output: &str) -> bool {
    let haystack = output.to_ascii_lowercase();
    PROVIDER_UNAVAILABLE_MARKERS
        .iter()
        .any(|marker| haystack.contains(marker))
}

/// True for a non-zero harness exit whose output says the provider is unavailable.
fn harness_error_is_provider_unavailable(workspace_root: &Path, err: &HarnessError) -> bool {
    match err {
        HarnessError::NonZeroExit { stdout, stderr, .. } => {
            is_provider_unavailable(stdout)
                || is_provider_unavailable(stderr)
                || usage_limit_from_error(workspace_root, err, now_epoch_secs()).is_some()
        }
        _ => usage_limit_from_error(workspace_root, err, now_epoch_secs()).is_some(),
    }
}

/// Cooperative stop conditions checked by the scheduler and every worker.
struct StopSignal<'a> {
    /// In-process pause flag supplied by the caller (desktop app).
    pause_flag: Option<&'a Arc<AtomicBool>>,
    /// Set when a pause request arrives through the inbox from another process.
    inbox_pause: &'a AtomicBool,
}

impl StopSignal<'_> {
    fn requested(&self) -> bool {
        is_paused(self.pause_flag)
            || self.inbox_pause.load(Ordering::SeqCst)
            || shutdown_requested()
    }
}

/// Sleep for `duration`, waking early if a pause or shutdown is requested.
fn sleep_unless_stopped(duration: Duration, stop: &StopSignal<'_>) {
    let deadline = std::time::Instant::now() + duration;
    while !stop.requested() {
        let now = std::time::Instant::now();
        if now >= deadline {
            break;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(200)));
    }
}

fn truncate_output(s: &str, max_len: usize) -> String {
    let trimmed = s.trim();
    if trimmed.len() <= max_len {
        trimmed.to_string()
    } else {
        let mut end = max_len;
        while !trimmed.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        format!("{}…(truncated)", &trimmed[..end])
    }
}

/// Seconds since the Unix epoch (for the CLI's elapsed times).
pub fn now_epoch_secs_pub() -> u64 {
    now_epoch_secs()
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Canonical path to `<workspace_root>/.prism/state/run-state.json`.
pub fn run_state_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(RUN_STATE_REL_PATH)
}

/// Load persisted `RunState` from `.prism/state/run-state.json` if it exists.
pub fn load_run_state(workspace_root: &Path) -> Result<Option<RunState>, RunnerError> {
    let path = run_state_path(workspace_root);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&path).map_err(|source| RunnerError::StateIo {
        path: path.display().to_string(),
        source,
    })?;
    let state: RunState = serde_json::from_str(&raw).map_err(|source| RunnerError::StateJson {
        path: path.display().to_string(),
        source,
    })?;
    Ok(Some(state))
}

/// Atomically persist `RunState` to `.prism/state/run-state.json`.
pub fn save_run_state(workspace_root: &Path, state: &RunState) -> Result<PathBuf, RunnerError> {
    let path = run_state_path(workspace_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| RunnerError::StateIo {
            path: parent.display().to_string(),
            source,
        })?;
    }
    let serialized =
        serde_json::to_string_pretty(state).map_err(|source| RunnerError::StateJson {
            path: path.display().to_string(),
            source,
        })?;
    crate::fs_util::atomic_write(&path, format!("{serialized}\n").as_bytes()).map_err(
        |source| RunnerError::StateIo {
            path: path.display().to_string(),
            source,
        },
    )?;
    Ok(path)
}

/// Canonical path to `<workspace_root>/.prism/state/events.jsonl` (one JSON `RunEvent` per line).
pub fn events_log_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(EVENTS_LOG_REL_PATH)
}

/// Record a run event: append it to `events.jsonl` (the complete history) and keep only the most
/// recent [`MAX_EVENTS_IN_RUN_STATE`] in `state.events`, so `run-state.json` stays small.
static PROGRESS_TO_STDOUT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Turn the one-line progress on stdout on or off (`prism run` turns it on, so a redirected
/// `> run.log` shows what the run is doing).
pub fn set_progress_stdout(on: bool) {
    PROGRESS_TO_STDOUT.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// The terse stdout line of a notable event (a dispatch, a merge, a milestone, acceptance, a wait
/// for a person, an escalation or an error); `None` for the rest.
pub fn progress_line(event: &RunEvent) -> Option<String> {
    let message = event.message.trim();
    let text: String = match event.event_type.as_str() {
        "merge" | "milestone_e2e" | "acceptance" | "escalation" | "error" => message.to_string(),
        "info" if message.starts_with("Dispatching ") => {
            // Drop the checkout path and the session detail: the log stays one short line.
            let cut = [" in /", " at /"]
                .iter()
                .filter_map(|m| message.find(m))
                .min()
                .unwrap_or(message.len());
            message[..cut].to_string()
        }
        "human_wait" => {
            let first = message.split(". ").next().unwrap_or(message);
            format!("{first}. `prism status` shows what each one needs.")
        }
        _ => return None,
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = if text.chars().count() > 200 {
        let cut: String = text.chars().take(200).collect();
        format!("{cut}...")
    } else {
        text
    };
    let secs = event.timestamp_epoch_secs % 86_400;
    Some(format!(
        "[{:02}:{:02}:{:02}] {text}",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    ))
}

pub fn record_event(
    workspace_root: &Path,
    state: &mut RunState,
    event: RunEvent,
) -> Result<(), RunnerError> {
    if PROGRESS_TO_STDOUT.load(std::sync::atomic::Ordering::SeqCst) {
        if let Some(line) = progress_line(&event) {
            println!("{line}");
        }
    }
    let path = events_log_path(workspace_root);
    let io_err = |source: std::io::Error| RunnerError::StateIo {
        path: path.display().to_string(),
        source,
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io_err)?;
    }
    let mut line = serde_json::to_string(&event).map_err(|source| RunnerError::StateJson {
        path: path.display().to_string(),
        source,
    })?;
    line.push('\n');
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .map_err(io_err)?;
    std::io::Write::write_all(&mut file, line.as_bytes()).map_err(io_err)?;

    state.events.push(event);
    if state.events.len() > MAX_EVENTS_IN_RUN_STATE {
        let excess = state.events.len() - MAX_EVENTS_IN_RUN_STATE;
        state.events.drain(..excess);
    }
    Ok(())
}

/// Initialize an idle `RunState` snapshot from the current workspace DAG and config without executing.
pub fn init_run_state_from_workspace(
    workspace_root: &Path,
    dag: &TicketDag,
    dag_path: &Path,
    config: &PrismConfig,
    max_parallel: usize,
) -> Result<RunState, RunnerError> {
    let now = now_epoch_secs();
    let integration_branch = detect_git_branch(workspace_root).unwrap_or_else(|_| "master".into());
    let mut tickets = HashMap::new();
    let worktrees = crate::worktree::WorktreeManager::with_default_root(workspace_root);

    for ticket in &dag.tickets {
        let mut ts = new_ticket_run_state(ticket, config)?;
        // A ticket the committed plan shows mid-build but whose worktree is not on this computer
        // (a fresh copy of a project): start it again from the first step so Resume can pick it
        // up. When the worktree is here (an interrupted run on this machine) it carries on where
        // it stopped. The committed plan itself is left as it is.
        let worktree_here = worktrees
            .worktree_path_for(&ticket.id)
            .map(|p| p.is_dir())
            .unwrap_or(false);
        if matches!(ticket.status, TicketStatus::InProgress | TicketStatus::InQa) && !worktree_here
        {
            ts.status = TicketStatus::Queued;
            ts.worktree_branch = None;
            ts.state_machine.current_index = 0;
        }
        if ticket.status == TicketStatus::Blocked {
            ts.escalation = Some(EscalationRecord {
                ticket_id: ticket.id.clone(),
                kind: "blocked".to_string(),
                target_planning_state: Some("spec_prd".to_string()),
                reason: rec(workspace_root, "reason_blocked_in_plan", &[]).to_string(),
                resolved: false,
                resolution_note: None,
            });
        }
        tickets.insert(ticket.id.clone(), ts);
    }

    let milestones_completed = dag
        .milestones
        .iter()
        .filter(|m| m.vision_e2e_passed)
        .map(|m| m.id.clone())
        .collect();

    Ok(RunState {
        last_config_fingerprint: None,
        seen_config_fingerprints: Vec::new(),
        run_id: format!("run-{now}"),
        status: dag.initial_run_status(),
        dag_path: dag_path.display().to_string(),
        domain_profile: dag.resolved_domain_profile().to_string(),
        max_parallel: max_parallel.max(1),
        integration_branch,
        started_at_epoch_secs: now,
        updated_at_epoch_secs: now,
        pause_requested: false,
        tickets,
        milestones_completed,
        events: Vec::new(),
        pending_milestone_replans: Vec::new(),
        replan_attempts: HashMap::new(),
        restricted_passes: HashMap::new(),
        lineage_root: HashMap::new(),
        lineage_interventions: HashMap::new(),
        lineage_promotions: HashMap::new(),
        rejected_plans: HashMap::new(),
        usage_by_model: HashMap::new(),
        usage_by_role: HashMap::new(),
        needs_human: HashMap::new(),
        planner_feedback: HashMap::new(),
        planner_rejected_plan: HashMap::new(),
        usage_by_harness: HashMap::new(),
        usage_on_fallback: TokenUsage::default(),
        waiting_for_usage: Vec::new(),
        base_broken: std::collections::BTreeMap::new(),
        setup_generation: 0,
        human_requests: std::collections::BTreeMap::new(),
        pack_alerts: std::collections::BTreeMap::new(),
        human_hints: std::collections::BTreeMap::new(),
        auto_decisions: Vec::new(),
        reviews: std::collections::BTreeMap::new(),
        review_rounds: std::collections::BTreeMap::new(),
        acceptance: None,
        missing_prerequisites: Vec::new(),
        dispatching: HashSet::new(),
        active_steps: Vec::new(),
        in_flight: HashSet::new(),
        stopped: false,
        max_run_usd_override: None,
    })
}

fn info_event(ticket_id: Option<&str>, event_type: &str, message: String) -> RunEvent {
    RunEvent {
        config: None,
        timestamp_epoch_secs: now_epoch_secs(),
        ticket_id: ticket_id.map(str::to_string),
        milestone_id: None,
        event_type: event_type.into(),
        state: None,
        model: None,
        command: None,
        exit_code: None,
        tokens: None,
        usage: None,
        session: None,
        agent: None,
        estimated: false,
        message,
    }
}

/// Apply `prism ticket submit` in memory: a human finished a human-assigned ticket. Their work is
/// committed on the ticket branch, recorded as an `attempt` by `human` with the files git reports,
/// and the ticket moves to the QA state so the normal QA agent, gates and merge apply.
fn apply_ticket_submission(
    workspace_root: &Path,
    config: &PrismConfig,
    state: &mut RunState,
    dag: &mut TicketDag,
    ticket_id: &str,
    summary: &str,
) -> Result<(), RunnerError> {
    let summary = summary.trim();
    if summary.is_empty() {
        return Err(RunnerError::TicketAction(
            "a submission needs a summary of what was done".into(),
        ));
    }
    let title = ticket_title(dag, ticket_id);
    let ts = state
        .tickets
        .get_mut(ticket_id)
        .ok_or_else(|| RunnerError::UnknownTicket(ticket_id.to_string()))?;
    if ts.status != TicketStatus::AwaitingHuman {
        return Err(RunnerError::TicketAction(format!(
            "ticket {ticket_id} is {}, not awaiting_human; there is nothing to submit",
            ts.status.as_str()
        )));
    }
    if ts.awaiting_request.is_some() {
        return Err(RunnerError::TicketAction(format!(
            "ticket {ticket_id} waits for your answer to a request (see its card in Agent Chat), not for work; answer it with `prism ticket resolve {ticket_id} --note \"...\"`"
        )));
    }
    if !ts.missing_prerequisites.is_empty() {
        return Err(RunnerError::TicketAction(format!(
            "ticket {ticket_id} waits for tools that are not installed ({}); install them (`prism doctor` lists what is missing) and start the run again",
            ts.missing_prerequisites.join(", ")
        )));
    }
    if let Some(gate) = ts.awaiting_approval.as_deref() {
        return Err(RunnerError::TicketAction(format!(
            "ticket {ticket_id} is waiting for approval at '{gate}', not for submitted work; use `prism ticket approve {ticket_id}` or `prism ticket reject {ticket_id} --note \"...\"`"
        )));
    }
    let wt_path = ts
        .worktree_path
        .as_deref()
        .map(PathBuf::from)
        .or_else(|| {
            WorktreeManager::new(workspace_root, &config.git.worktree_root)
                .worktree_path_for(ticket_id)
                .ok()
        })
        .filter(|p| p.is_dir())
        .ok_or_else(|| {
            RunnerError::TicketAction(format!(
                "the worktree of ticket {ticket_id} no longer exists; run `prism run` to prepare it again"
            ))
        })?;
    let current = ts.state_machine.current_index;
    let target = (current + 1..ts.state_machine.states.len())
        .find(|idx| {
            let s = &ts.state_machine.states[*idx];
            s.is_merge_gate() && !s.is_milestone_scope()
        })
        .or_else(|| (current + 1 < ts.state_machine.states.len()).then_some(current + 1))
        .ok_or_else(|| {
            RunnerError::TicketAction(format!(
                "the implementation state machine has no state after '{}' to review ticket {ticket_id}",
                ts.state_machine.current_state().id
            ))
        })?;

    let changed_files = changed_files_in_worktree(&wt_path, workspace_root);
    let wt_nm = wt_path.join("node_modules");
    if let Ok(meta) = std::fs::symlink_metadata(&wt_nm) {
        if meta.file_type().is_symlink() {
            let _ = std::fs::remove_file(&wt_nm);
        }
    }
    let scope = dag
        .tickets
        .iter()
        .find(|t| t.id == ticket_id)
        .and_then(|t| load_scope(workspace_root, t.scope.as_deref()));
    commit_worktree_changes(
        &wt_path,
        &format!("feat({ticket_id}): {title} (human)"),
        scope.as_ref(),
    )?;

    let from_id = ts.state_machine.current_state().id.clone();
    let to_id = ts.state_machine.states[target].id.clone();
    ts.state_machine.current_index = target;
    ts.state_machine
        .history
        .push(crate::state_machine::TransitionRecord {
            from_state: from_id.clone(),
            to_state: to_id.clone(),
            reason: rec(
                workspace_root,
                "human_submitted",
                &[("summary", summary.to_string())],
            ),
            escalated: false,
        });
    ts.status = if ts.state_machine.current_state().is_merge_gate() {
        TicketStatus::InQa
    } else {
        TicketStatus::InProgress
    };
    ts.last_implement_summary = Some(summary.to_string());
    ts.pending_resolution_note = None;
    let status = ts.status;
    if let Some(ticket) = dag.tickets.iter_mut().find(|t| t.id == ticket_id) {
        ticket.status = status;
        ticket.implementation_state = to_id.clone();
    }
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket_id,
            BoardKind::Attempt,
            "human",
            rec(
                workspace_root,
                "attempt_human",
                &[("summary", summary.to_string())],
            ),
        )
        .state(from_id.clone())
        .meta("signal", "advance")
        .meta("changed_files", changed_files),
    );
    if state.status == RunStatus::Paused || state.status == RunStatus::Blocked {
        state.status = RunStatus::Paused;
    }
    state.updated_at_epoch_secs = now_epoch_secs();
    let mut event = info_event(
        Some(ticket_id),
        "state_transition",
        format!("{from_id} -> {to_id}: submitted by a human: {summary}"),
    );
    event.state = Some(to_id);
    record_event(workspace_root, state, event)
}

/// Apply `prism ticket assign` in memory. `model` = `None` assigns the ticket to a human;
/// `Some(model_or_alias)` assigns it to that model after the `[models]` policy check.
fn apply_ticket_assignment(
    workspace_root: &Path,
    config: &PrismConfig,
    state: &mut RunState,
    dag: &mut TicketDag,
    ticket_id: &str,
    model: Option<&str>,
) -> Result<(), RunnerError> {
    if state.dispatching.contains(ticket_id) {
        return Err(RunnerError::TicketAction(format!(
            "ticket {ticket_id} is mid-dispatch (an agent is working on it right now); assign it again when that dispatch has finished"
        )));
    }
    let ticket = dag
        .tickets
        .iter_mut()
        .find(|t| t.id == ticket_id)
        .ok_or_else(|| RunnerError::UnknownTicket(ticket_id.to_string()))?;
    if ticket.status.is_done() {
        return Err(RunnerError::TicketAction(format!(
            "ticket {ticket_id} is {} and cannot be reassigned",
            ticket.status.as_str()
        )));
    }
    let description = match model.map(str::trim) {
        Some(model) => {
            let catalog = resolve_model_catalog_cached_or_configured(workspace_root, config);
            // `harness:model` also chooses the harness; only the model part is a model.
            let (harness, model_part) = split_harness_model(model);
            validate_model_selection(
                &config.models_config(),
                &catalog.effective_models,
                model_part,
            )
            .map_err(|e| RunnerError::TicketAction(format!("cannot assign {ticket_id}: {e}")))?;
            let model_owned = match harness {
                Some(harness) => format!("{harness}:{model_part}"),
                None => model_part.to_string(),
            };
            let model = model_owned.as_str();
            ticket.model_assignment.model = model.to_string();
            ticket.model_assignment.user_override = true;
            ticket.model_assignment.rationale = "Assigned by the user.".to_string();
            ticket.assignee = Assignee::Model;
            if ticket.status == TicketStatus::AwaitingHuman {
                // An agent picks up where the human left off.
                ticket.status = TicketStatus::InProgress;
            }
            let status = ticket.status;
            if let Some(ts) = state.tickets.get_mut(ticket_id) {
                ts.resolved_model = config.resolve_model_alias(model_part);
                ts.status = status;
                // Sessions belong to the previous assignee's model.
                ts.sessions.clear();
            }
            rec(
                workspace_root,
                "assignee_model",
                &[("model", model.to_string())],
            )
        }
        None => {
            ticket.assignee = Assignee::Human;
            if let Some(ts) = state.tickets.get_mut(ticket_id) {
                ts.sessions.clear();
            }
            rec(workspace_root, "assignee_human", &[])
        }
    };
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket_id,
            BoardKind::Decision,
            "human",
            rec(
                workspace_root,
                "assigned",
                &[("description", description.to_string())],
            ),
        )
        .meta("assignee", if model.is_some() { "model" } else { "human" }),
    );
    state.updated_at_epoch_secs = now_epoch_secs();
    record_event(
        workspace_root,
        state,
        info_event(
            Some(ticket_id),
            "info",
            format!("Ticket {ticket_id} assigned to {description}."),
        ),
    )
}

/// Load what a ticket command needs when no run is active.
fn load_for_ticket_command(
    workspace_root: &Path,
) -> Result<(PrismConfig, PathBuf, TicketDag, RunState), RunnerError> {
    let config = PrismConfig::load_from_file(workspace_root.join("prism.config.toml"))?;
    let dag_path = default_dag_path(workspace_root);
    let dag = TicketDag::load_from_file(&dag_path)?;
    let state = match load_run_state(workspace_root)? {
        Some(existing) => existing,
        None => init_run_state_from_workspace(workspace_root, &dag, &dag_path, &config, 2)?,
    };
    Ok((config, dag_path, dag, state))
}

/// A human submits their work on a human-assigned ticket (`prism ticket submit`).
///
/// Returns `Ok(true)` when applied now. While a run is active the request is queued in the inbox
/// and applied by the runner (`Ok(false)`); a problem is then reported as a run event and on the
/// ticket's board thread.
pub fn submit_ticket(
    workspace_root: &Path,
    ticket_id: &str,
    summary: &str,
) -> Result<bool, RunnerError> {
    if active_run_pid(workspace_root).is_some() {
        append_inbox_request(
            workspace_root,
            &ControlRequest::SubmitTicket {
                ticket_id: ticket_id.to_string(),
                summary: summary.trim().to_string(),
            },
        )?;
        return Ok(false);
    }
    let (config, dag_path, mut dag, mut state) = load_for_ticket_command(workspace_root)?;
    apply_ticket_submission(
        workspace_root,
        &config,
        &mut state,
        &mut dag,
        ticket_id,
        summary,
    )?;
    dag.save_to_file(&dag_path)?;
    save_run_state(workspace_root, &state)?;
    Ok(true)
}

/// Assign a ticket to a model (`Some(model_or_alias)`) or to a human (`None`)
/// (`prism ticket assign`). Same return convention as [`submit_ticket`].
pub fn assign_ticket(
    workspace_root: &Path,
    ticket_id: &str,
    model: Option<&str>,
) -> Result<bool, RunnerError> {
    if active_run_pid(workspace_root).is_some() {
        append_inbox_request(
            workspace_root,
            &ControlRequest::AssignTicket {
                ticket_id: ticket_id.to_string(),
                model: model.map(|m| m.trim().to_string()),
            },
        )?;
        return Ok(false);
    }
    let (config, dag_path, mut dag, mut state) = load_for_ticket_command(workspace_root)?;
    if !state.tickets.contains_key(ticket_id) {
        return Err(RunnerError::UnknownTicket(ticket_id.to_string()));
    }
    apply_ticket_assignment(
        workspace_root,
        &config,
        &mut state,
        &mut dag,
        ticket_id,
        model,
    )?;
    dag.save_to_file(&dag_path)?;
    save_run_state(workspace_root, &state)?;
    Ok(true)
}

/// Override a decision PRISM took itself (`prism decision override <id> <option|text>`): the
/// choice is recorded in the specification and a follow-up ticket is created when the ticket
/// already ran with the old one. Same return convention as [`submit_ticket`]; with `Ok(true)`
/// the message says what was done.
pub fn override_decision(
    workspace_root: &Path,
    id: &str,
    choice: &str,
) -> Result<(bool, String), RunnerError> {
    if active_run_pid(workspace_root).is_some() {
        append_inbox_request(
            workspace_root,
            &ControlRequest::DecisionOverride {
                id: id.trim().to_string(),
                choice: choice.trim().to_string(),
            },
        )?;
        return Ok((false, String::new()));
    }
    let (config, dag_path, mut dag, mut state) = load_for_ticket_command(workspace_root)?;
    let message = decide::apply_override(workspace_root, &config, &mut state, &mut dag, id, choice)
        .map_err(RunnerError::TicketAction)?;
    dag.save_to_file(&dag_path)?;
    save_run_state(workspace_root, &state)?;
    Ok((true, message))
}

/// Request a cooperative pause on the workspace's `RunState`.
///
/// While a run is active (in this or another process) the request is queued in
/// `.prism/state/inbox.jsonl` and the runner pauses itself; the returned state is the last
/// persisted snapshot with `pause_requested` set. With no active run the persisted state is
/// updated directly.
pub fn request_pause_run(workspace_root: &Path) -> Result<RunState, RunnerError> {
    let mut state = match load_run_state(workspace_root)? {
        Some(existing) => existing,
        None => {
            let config = PrismConfig::load_from_file(workspace_root.join("prism.config.toml"))?;
            let dag_path = default_dag_path(workspace_root);
            let dag = TicketDag::load_from_file(&dag_path)?;
            init_run_state_from_workspace(workspace_root, &dag, &dag_path, &config, 2)?
        }
    };
    state.pause_requested = true;

    if active_run_pid(workspace_root).is_some() {
        // The active runner is the single writer of run-state.json; hand the request to it.
        append_inbox_request(workspace_root, &ControlRequest::Pause)?;
        return Ok(state);
    }

    if state.status == RunStatus::Running || state.status == RunStatus::Idle {
        state.status = RunStatus::Paused;
    }
    state.updated_at_epoch_secs = now_epoch_secs();
    record_event(
        workspace_root,
        &mut state,
        info_event(
            None,
            "info",
            "Pause requested by user; the steps in flight will finish cleanly.".into(),
        ),
    )?;
    save_run_state(workspace_root, &state)?;
    Ok(state)
}

/// Clear a paused `EscalateToPlanning` or `Blocked` state for a ticket so the runner can resume it.
///
/// While a run is active (in this or another process) the request is queued in
/// `.prism/state/inbox.jsonl` and applied by the runner to its in-memory state at its next
/// scheduling iteration; the returned state is then the last persisted snapshot, NOT yet showing
/// the resolution. With no active run the DAG and run state files are updated directly.
pub fn resolve_ticket_escalation(
    workspace_root: &Path,
    ticket_id: &str,
    resolution_note: &str,
    resume_state: Option<&str>,
    dag_override: Option<&Path>,
) -> Result<RunState, RunnerError> {
    let config = PrismConfig::load_from_file(workspace_root.join("prism.config.toml"))?;
    let dag_path = dag_override
        .map(PathBuf::from)
        .unwrap_or_else(|| default_dag_path(workspace_root));
    let mut dag = TicketDag::load_from_file(&dag_path)?;

    let mut state = match load_run_state(workspace_root)? {
        Some(existing) => existing,
        None => init_run_state_from_workspace(workspace_root, &dag, &dag_path, &config, 2)?,
    };
    // A milestone card (`milestone:<id>`) is resolved like the milestone block it stands for.
    if let Some(milestone_id) = ticket_id.strip_prefix("milestone:") {
        resolve_milestone_block(workspace_root, milestone_id, resolution_note)?;
        return Ok(load_run_state(workspace_root)?.unwrap_or(state));
    }
    if !state.tickets.contains_key(ticket_id) {
        return Err(RunnerError::UnknownTicket(ticket_id.to_string()));
    }

    if active_run_pid(workspace_root).is_some() {
        // The active runner would overwrite a direct edit with its in-memory copy.
        append_inbox_request(
            workspace_root,
            &ControlRequest::ResolveEscalation {
                ticket_id: ticket_id.to_string(),
                resolution_note: resolution_note.trim().to_string(),
                resume_state: resume_state.map(str::to_string),
            },
        )?;
        return Ok(state);
    }

    apply_escalation_resolution(
        workspace_root,
        &mut state,
        &mut dag,
        ticket_id,
        resolution_note,
        resume_state,
    )?;
    dag.save_to_file(&dag_path)?;
    save_run_state(workspace_root, &state)?;
    Ok(state)
}

/// Clear a ticket's escalation and requeue it, in memory only (no events, no files). Returns the
/// state the ticket resumes in. Shared by human resolutions and the autonomous planner.
///
/// Also resets the per-ticket loop counters that cause blocks (`qa_rounds`, `merge_gate_failures`)
/// and takes the ticket off the waiting-for-a-human list.
pub(crate) fn resolve_escalation_in_memory(
    state: &mut RunState,
    dag: &mut TicketDag,
    ticket_id: &str,
    resolution_note: &str,
    resume_state: Option<&str>,
) -> Result<String, RunnerError> {
    let t_state = state
        .tickets
        .get_mut(ticket_id)
        .ok_or_else(|| RunnerError::UnknownTicket(ticket_id.to_string()))?;

    t_state.state_machine.clear_escalation();
    if let Some(target_state_id) = resume_state.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(idx) = t_state.state_machine.index_of(target_state_id) {
            t_state.state_machine.current_index = idx;
        }
    } else if t_state.state_machine.current_state().is_merge_gate()
        && t_state
            .escalation
            .as_ref()
            .map(|e| e.kind == "required_command_failed")
            .unwrap_or(false)
    {
        // A failed QA gate goes back to the implementer rather than re-running QA unchanged.
        t_state.state_machine.current_index = rework_index(&t_state.state_machine);
    }

    if let Some(ref mut esc) = t_state.escalation {
        esc.resolved = true;
        esc.resolution_note = Some(resolution_note.trim().to_string());
    }
    t_state.pending_resolution_note = Some(resolution_note.trim().to_string());
    t_state.status = TicketStatus::Queued;
    t_state.qa_rounds = 0;
    t_state.fail_rounds.clear();
    t_state.merge_gate_failures = 0;
    t_state.gate_decision = None;
    t_state.awaiting_approval = None;
    t_state.waiting_for_usage = None;
    let next_state_id = t_state.state_machine.current_state().id.clone();

    // Mirror resumed status back into tickets-dag.json
    if let Some(ticket) = dag.tickets.iter_mut().find(|t| t.id == ticket_id) {
        ticket.status = TicketStatus::Queued;
        ticket.implementation_state = next_state_id.clone();
    }
    state.needs_human.remove(ticket_id);
    state.planner_feedback.remove(ticket_id);
    state.planner_rejected_plan.remove(ticket_id);
    // A review held for the planner ends with the human's decision.
    let review_key = review_subject(ticket_id);
    state.reviews.remove(&review_key);
    state.needs_human.remove(&review_key);
    state.planner_feedback.remove(&review_key);
    state.planner_rejected_plan.remove(&review_key);
    state.replan_attempts.remove(&review_key);
    state.restricted_passes.remove(&review_key);
    state.review_rounds.remove(&review_key);
    state.updated_at_epoch_secs = now_epoch_secs();
    if state.status == RunStatus::Blocked {
        state.status = RunStatus::Paused;
    }
    Ok(next_state_id)
}

/// Apply a human's escalation resolution to in-memory run state and DAG (shared by the direct
/// path and the runner's inbox). Callers persist both afterwards.
fn apply_escalation_resolution(
    workspace_root: &Path,
    state: &mut RunState,
    dag: &mut TicketDag,
    ticket_id: &str,
    resolution_note: &str,
    resume_state: Option<&str>,
) -> Result<(), RunnerError> {
    // A ticket that waits on a request for a person: the answer releases everything with that
    // cause, not just this ticket.
    if human::answer(workspace_root, state, dag, ticket_id, resolution_note)? {
        state.updated_at_epoch_secs = now_epoch_secs();
        let mut event = info_event(
            Some(ticket_id),
            "escalation",
            format!(
                "Request for a human answered through {ticket_id}: {}",
                resolution_note.trim()
            ),
        );
        event.state = state
            .tickets
            .get(ticket_id)
            .map(|t| t.state_machine.current_state().id.clone());
        return record_event(workspace_root, state, event);
    }
    let open_kind = state
        .tickets
        .get(ticket_id)
        .and_then(|t| t.escalation.as_ref())
        .filter(|e| !e.resolved)
        .map(|e| e.kind.clone());
    if open_kind.as_deref() == Some(escalate::KIND_PROMOTION) {
        return escalate::answer(workspace_root, state, dag, ticket_id, resolution_note);
    }
    // A spiral card answered with `stop`: the person takes the ticket over.
    if open_kind.as_deref() == Some(KIND_SPIRAL)
        && resolution_note.trim().eq_ignore_ascii_case("stop")
    {
        if let Some(ticket) = dag.tickets.iter_mut().find(|t| t.id == ticket_id) {
            ticket.assignee = Assignee::Human;
        }
        if let Some(ts) = state.tickets.get_mut(ticket_id) {
            ts.sessions.clear();
        }
    }
    let next_state_id =
        resolve_escalation_in_memory(state, dag, ticket_id, resolution_note, resume_state)?;
    // A person answered: earlier failures no longer count toward the anti-spiral bound.
    if let Some(ts) = state.tickets.get_mut(ticket_id) {
        ts.streak_from = ts.runs.len();
    }
    // A human decision gives the planner a fresh allowance for this ticket.
    state.replan_attempts.remove(ticket_id);
    state.restricted_passes.remove(ticket_id);
    forget_lineage(state, ticket_id);
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket_id,
            BoardKind::Decision,
            "human",
            rec(
                workspace_root,
                "escalation_resolved",
                &[
                    ("next_state_id", next_state_id.to_string()),
                    ("note", resolution_note.trim().to_string()),
                ],
            ),
        )
        .state(next_state_id.clone()),
    );
    let mut event = info_event(
        Some(ticket_id),
        "escalation",
        format!(
            "Escalation resolved for {ticket_id}: {}",
            resolution_note.trim()
        ),
    );
    event.state = Some(next_state_id);
    record_event(workspace_root, state, event)
}

/// Append an entry to the ticket board. The board is advisory memory: a failed write must never
/// stop a run, so the error is only reported on stderr.
fn post_board(workspace_root: &Path, entry: BoardEntry) -> Option<BoardEntry> {
    match append_board_entry(workspace_root, entry) {
        Ok(stored) => Some(stored),
        Err(err) => {
            eprintln!("prism: could not write to the ticket board: {err}");
            None
        }
    }
}

/// Clear a milestone the autonomous planner gave up on, in memory: its end-to-end check becomes
/// eligible again and the planner gets a fresh allowance.
fn apply_milestone_resolution(
    workspace_root: &Path,
    state: &mut RunState,
    milestone_id: &str,
    resolution_note: &str,
) -> Result<(), RunnerError> {
    let subject = milestone_subject(milestone_id);
    state
        .pending_milestone_replans
        .retain(|r| r.milestone_id != milestone_id);
    state.needs_human.remove(&subject);
    // A permission card of this milestone ends with its block; an answer of 1 or 2 applies it.
    let permission_keys: Vec<String> = state
        .human_requests
        .iter()
        .filter(|(key, request)| {
            key.starts_with(human::PERMISSION_KEY_PREFIX) && request.tickets.contains(&subject)
        })
        .map(|(key, _)| key.clone())
        .collect();
    for key in permission_keys {
        human::apply_permission_answer(workspace_root, &key, resolution_note);
        let others = state.human_requests.get_mut(&key).is_some_and(|request| {
            request.tickets.retain(|t| t != &subject);
            !request.tickets.is_empty()
        });
        if !others {
            state.human_requests.remove(&key);
            state.needs_human.remove(&key);
        }
    }
    state.human_hints.remove(&subject);
    state.planner_feedback.remove(&subject);
    state.planner_rejected_plan.remove(&subject);
    state.replan_attempts.remove(&subject);
    state.restricted_passes.remove(&subject);
    let review_key = review_subject(&subject);
    state.reviews.remove(&review_key);
    state.needs_human.remove(&review_key);
    state.planner_feedback.remove(&review_key);
    state.planner_rejected_plan.remove(&review_key);
    state.replan_attempts.remove(&review_key);
    state.restricted_passes.remove(&review_key);
    state.review_rounds.remove(&review_key);
    forget_lineage(state, &subject);
    if state.status == RunStatus::Blocked {
        state.status = RunStatus::Paused;
    }
    state.updated_at_epoch_secs = now_epoch_secs();
    post_board(
        workspace_root,
        BoardEntry::new(
            subject,
            BoardKind::Decision,
            "human",
            rec(
                workspace_root,
                "milestone_resolved",
                &[("note", resolution_note.trim().to_string())],
            ),
        ),
    );
    let mut event = info_event(
        None,
        "escalation",
        format!(
            "Milestone {milestone_id} block resolved: {}",
            resolution_note.trim()
        ),
    );
    event.milestone_id = Some(milestone_id.to_string());
    record_event(workspace_root, state, event)
}

/// Resolve a milestone that is waiting for a human (the planner gave up on it or its end-to-end
/// agent reported `blocked`). Its end-to-end check is dispatched again by the next run.
///
/// While a run is active the request is queued in the inbox and applied by the runner.
pub fn resolve_milestone_block(
    workspace_root: &Path,
    milestone_id: &str,
    resolution_note: &str,
) -> Result<(), RunnerError> {
    if active_run_pid(workspace_root).is_some() {
        return append_inbox_request(
            workspace_root,
            &ControlRequest::ResolveMilestone {
                milestone_id: milestone_id.to_string(),
                resolution_note: resolution_note.trim().to_string(),
            },
        );
    }
    let Some(mut state) = load_run_state(workspace_root)? else {
        return Ok(());
    };
    apply_milestone_resolution(workspace_root, &mut state, milestone_id, resolution_note)?;
    save_run_state(workspace_root, &state)?;
    Ok(())
}

/// Add a comment to the ticket board. While a run is active the comment goes through the inbox,
/// so the runner stays the single writer of workspace state; otherwise it is appended directly.
pub fn post_board_comment(
    workspace_root: &Path,
    subject: &str,
    body: &str,
    author_role: &str,
    author_model: Option<&str>,
    state_id: Option<&str>,
) -> Result<bool, RunnerError> {
    if active_run_pid(workspace_root).is_some() {
        append_inbox_request(
            workspace_root,
            &ControlRequest::BoardComment {
                subject: subject.to_string(),
                body: body.to_string(),
                author_role: author_role.to_string(),
                author_model: author_model.map(str::to_string),
                state_id: state_id.map(str::to_string),
            },
        )?;
        return Ok(false);
    }
    let mut entry = BoardEntry::new(subject, BoardKind::Comment, author_role, body);
    entry.author_model = author_model.map(str::to_string);
    entry.state_id = state_id.map(str::to_string);
    append_board_entry(workspace_root, entry).map_err(|source| RunnerError::StateIo {
        path: crate::board::board_path(workspace_root)
            .display()
            .to_string(),
        source,
    })?;
    Ok(true)
}

/// Drain `.prism/state/inbox.jsonl` under the state lock and apply each request to the runner's
/// in-memory state, then persist. Returns how many requests were taken.
///
/// `honour_pause` is false for the first drain of a run: a pause still queued from a previous run
/// must not stop the new one.
fn apply_inbox_requests(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    state_lock: &Mutex<(RunState, TicketDag)>,
    inbox_pause: &AtomicBool,
    honour_pause: bool,
) -> Result<usize, RunnerError> {
    let mut guard = lock_state(state_lock);
    let requests = drain_inbox(workspace_root)?;
    if requests.is_empty() {
        return Ok(0);
    }
    let (ref mut rs, ref mut dag) = *guard;
    let count = requests.len();
    for request in requests {
        match request {
            Ok(ControlRequest::Pause) => {
                let message = if honour_pause {
                    inbox_pause.store(true, Ordering::SeqCst);
                    rs.pause_requested = true;
                    "Pause requested via inbox; in-flight agent steps will finish, then the run pauses."
                } else {
                    "Ignored a pause request left over from a previous run."
                };
                record_event(
                    workspace_root,
                    rs,
                    info_event(None, "info", message.to_string()),
                )?;
            }
            Ok(ControlRequest::ResolveEscalation {
                ticket_id,
                resolution_note,
                resume_state,
            }) => {
                let status = rs.tickets.get(&ticket_id).map(|t| t.status);
                match status {
                    Some(TicketStatus::Blocked | TicketStatus::Queued | TicketStatus::AwaitingHuman) => {
                        apply_escalation_resolution(
                            workspace_root,
                            rs,
                            dag,
                            &ticket_id,
                            &resolution_note,
                            resume_state.as_deref(),
                        )?;
                        // The resolved ticket is schedulable again in this same run.
                        if rs.status != RunStatus::Running {
                            rs.status = RunStatus::Running;
                        }
                    }
                    Some(other) => record_event(
                        workspace_root,
                        rs,
                        info_event(
                            Some(&ticket_id),
                            "info",
                            format!(
                                "Ignored escalation resolution for {ticket_id}: ticket is {other:?}, not blocked."
                            ),
                        ),
                    )?,
                    None => record_event(
                        workspace_root,
                        rs,
                        info_event(
                            None,
                            "error",
                            format!("Ignored escalation resolution for unknown ticket '{ticket_id}'."),
                        ),
                    )?,
                }
            }
            Ok(ControlRequest::RecordStandupArtifact {
                milestone_id,
                artifact_rel,
            }) => {
                if let Some(m) = dag.milestones.iter_mut().find(|m| m.id == milestone_id) {
                    m.standup_review_artifact = Some(artifact_rel);
                }
            }
            Ok(ControlRequest::BoardComment {
                subject,
                body,
                author_role,
                author_model,
                state_id,
            }) => {
                let mut entry = BoardEntry::new(subject, BoardKind::Comment, author_role, body);
                entry.author_model = author_model;
                entry.state_id = state_id;
                post_board(workspace_root, entry);
            }
            Ok(
                request @ (ControlRequest::SubmitTicket { .. }
                | ControlRequest::AssignTicket { .. }
                | ControlRequest::GateDecision { .. }),
            ) => {
                let (ticket_id, what, result) = match &request {
                    ControlRequest::GateDecision {
                        ticket_id,
                        approved,
                        note,
                    } => (
                        ticket_id.clone(),
                        if *approved { "approval" } else { "rejection" },
                        apply_gate_decision(workspace_root, rs, dag, ticket_id, *approved, note),
                    ),
                    ControlRequest::SubmitTicket { ticket_id, summary } => (
                        ticket_id.clone(),
                        "submission",
                        apply_ticket_submission(
                            workspace_root,
                            config,
                            rs,
                            dag,
                            ticket_id,
                            summary,
                        ),
                    ),
                    ControlRequest::AssignTicket { ticket_id, model } => (
                        ticket_id.clone(),
                        "assignment",
                        apply_ticket_assignment(
                            workspace_root,
                            config,
                            rs,
                            dag,
                            ticket_id,
                            model.as_deref(),
                        ),
                    ),
                    _ => unreachable!("matched above"),
                };
                match result {
                    Ok(()) => {
                        if rs.status != RunStatus::Running {
                            rs.status = RunStatus::Running;
                        }
                    }
                    Err(err) => {
                        // The requester is another process: tell it where it will look.
                        let message = rec(
                            workspace_root,
                            "request_rejected",
                            &[
                                ("what", rec(workspace_root, &format!("what.{what}"), &[])),
                                ("ticket_id", ticket_id.to_string()),
                                ("err", err.to_string()),
                            ],
                        );
                        if rs.tickets.contains_key(&ticket_id) {
                            post_board(
                                workspace_root,
                                BoardEntry::new(
                                    ticket_id.clone(),
                                    BoardKind::Comment,
                                    ORCHESTRATOR_ROLE,
                                    message.clone(),
                                )
                                .meta("outcome", "rejected"),
                            );
                        }
                        record_event(
                            workspace_root,
                            rs,
                            info_event(Some(&ticket_id), "error", message),
                        )?;
                    }
                }
            }
            Ok(ControlRequest::AcceptanceApprove { ids }) => {
                match acceptance::apply_approval(workspace_root, rs, &ids) {
                    Ok(message) => {
                        record_event(workspace_root, rs, info_event(None, "acceptance", message))?;
                        if rs.status != RunStatus::Running {
                            rs.status = RunStatus::Running;
                        }
                    }
                    Err(problem) => {
                        record_event(workspace_root, rs, info_event(None, "error", problem))?
                    }
                }
            }
            Ok(ControlRequest::DecisionOverride { id, choice }) => {
                match decide::apply_override(workspace_root, config, rs, dag, &id, &choice) {
                    Ok(message) => {
                        record_event(workspace_root, rs, info_event(None, "info", message))?;
                        if rs.status != RunStatus::Running {
                            rs.status = RunStatus::Running;
                        }
                    }
                    Err(problem) => {
                        record_event(workspace_root, rs, info_event(None, "error", problem))?
                    }
                }
            }
            Ok(ControlRequest::ResolveMilestone {
                milestone_id,
                resolution_note,
            }) => {
                apply_milestone_resolution(workspace_root, rs, &milestone_id, &resolution_note)?;
                if rs.status != RunStatus::Running {
                    rs.status = RunStatus::Running;
                }
            }
            Ok(ControlRequest::AppendIncrement { increment }) => {
                match crate::increment::apply_to_state(workspace_root, config, rs, dag, &increment)
                {
                    Ok(new_ids) => {
                        record_event(
                            workspace_root,
                            rs,
                            info_event(
                                None,
                                "info",
                                format!(
                                    "Added the release \"{}\" to the plan: {}.",
                                    increment.milestone_label.trim(),
                                    new_ids.join(", ")
                                ),
                            ),
                        )?;
                        if rs.status != RunStatus::Running {
                            rs.status = RunStatus::Running;
                        }
                    }
                    Err(problem) => record_event(
                        workspace_root,
                        rs,
                        info_event(
                            None,
                            "error",
                            format!("Ignored an increment that does not fit the plan: {problem}"),
                        ),
                    )?,
                }
            }
            Err(raw) => record_event(
                workspace_root,
                rs,
                info_event(
                    None,
                    "error",
                    format!(
                        "Ignored malformed inbox request: {}",
                        truncate_output(&raw, 200)
                    ),
                ),
            )?,
        }
    }
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs)?;
    dag.save_to_file(dag_path)?;
    Ok(count)
}

/// Record a milestone's generated stand-up review artifact in the ticket DAG.
///
/// While a run is active the update is queued in the inbox (the runner owns the DAG file) and
/// `Ok(false)` is returned; otherwise `dag` is updated and saved atomically and `Ok(true)` returned.
pub fn record_standup_artifact(
    workspace_root: &Path,
    dag_path: &Path,
    dag: &mut TicketDag,
    milestone_id: &str,
    artifact_rel: &str,
) -> Result<bool, RunnerError> {
    if active_run_pid(workspace_root).is_some() {
        append_inbox_request(
            workspace_root,
            &ControlRequest::RecordStandupArtifact {
                milestone_id: milestone_id.to_string(),
                artifact_rel: artifact_rel.to_string(),
            },
        )?;
        return Ok(false);
    }
    if let Some(milestone) = dag.milestones.iter_mut().find(|m| m.id == milestone_id) {
        milestone.standup_review_artifact = Some(artifact_rel.to_string());
        dag.save_to_file(dag_path)?;
    }
    Ok(true)
}

pub fn default_dag_path(workspace_root: &Path) -> PathBuf {
    let primary = workspace_root.join(".prism").join("tickets-dag.json");
    if primary.is_file() {
        primary
    } else {
        workspace_root.join("tickets-dag.json")
    }
}

// ---------------------------------------------------------------------------------------------
// Usage availability
// ---------------------------------------------------------------------------------------------

fn find_usage_wait<'a>(
    config: &PrismConfig,
    rs: &'a RunState,
    pair: &AgentPair,
) -> Option<&'a UsageWait> {
    let wanted = config.canonical_pair(pair);
    rs.waiting_for_usage
        .iter()
        .find(|w| config.canonical_pair(&w.pair) == wanted)
}

/// The pair to dispatch `agent` to right now, given which pairs are out of usage.
fn choose_for(config: &PrismConfig, rs: &RunState, agent: &ResolvedAgent) -> AgentChoice {
    choose_agent(config, agent, &|pair| {
        find_usage_wait(config, rs, pair).is_some()
    })
}

/// Record that `pair` is out of usage (a no-op when it already is). Returns the wait entry.
fn mark_pair_exhausted(
    rs: &mut RunState,
    config: &PrismConfig,
    pair: &AgentPair,
    limit: &UsageLimit,
) -> UsageWait {
    if let Some(existing) = find_usage_wait(config, rs, pair) {
        return existing.clone();
    }
    let runner_cfg = config.runner_config();
    let now = now_epoch_secs();
    let next_probe = limit
        .resume_at_epoch_secs
        .filter(|at| *at > now)
        .unwrap_or_else(|| now + probe_delay_secs(&runner_cfg.usage_probe_secs, 0));
    let wait = UsageWait {
        pair: config.canonical_pair(pair),
        since_epoch_secs: now,
        resume_at_epoch_secs: limit.resume_at_epoch_secs,
        next_probe_at_epoch_secs: next_probe,
        reason: limit.reason.clone(),
        probes: 0,
        gave_up: runner_cfg.max_usage_wait_secs == 0,
        tickets: Vec::new(),
    };
    rs.waiting_for_usage.push(wait.clone());
    wait
}

/// The agent a ticket's current state needs and what it would do if dispatched now. `None` when
/// the state needs no agent (a commands step, a human gate, a human assignee, the milestone tail).
fn ticket_agent_choice(
    config: &PrismConfig,
    rs: &RunState,
    ticket: &Ticket,
    ts: &TicketRunState,
) -> Option<AgentChoice> {
    let state = ts.state_machine.current_state();
    if state.is_milestone_scope() || state.step_kind() != StepKind::Agent {
        return None;
    }
    if ticket.assignee == Assignee::Human
        && (state.is_rework_target() || state.has_role(StateRole::TestAuthor))
    {
        return None;
    }
    let agent = resolve_state_agent(config, state, ticket);
    Some(choose_for(config, rs, &agent))
}

/// Put a ticket into (or keep it in) the waiting-for-usage condition: marker on the ticket, the
/// ticket listed on the pair's wait entry, and, the first time, a board entry plus a run event.
fn note_ticket_waiting(
    workspace_root: &Path,
    config: &PrismConfig,
    rs: &mut RunState,
    ticket_id: &str,
    waiting_on: &AgentPair,
) -> Result<(), RunnerError> {
    let Some(wait) = find_usage_wait(config, rs, waiting_on).cloned() else {
        return Ok(());
    };
    for entry in rs.waiting_for_usage.iter_mut() {
        if entry.pair == wait.pair {
            if !entry.tickets.iter().any(|t| t == ticket_id) {
                entry.tickets.push(ticket_id.to_string());
            }
        } else {
            entry.tickets.retain(|t| t != ticket_id);
        }
    }
    let marker = TicketUsageWait {
        harness: wait.pair.harness.clone(),
        model: wait.pair.model.clone(),
        since_epoch_secs: now_epoch_secs(),
        resume_at_epoch_secs: wait.resume_at_epoch_secs,
    };
    let Some(ts) = rs.tickets.get_mut(ticket_id) else {
        return Ok(());
    };
    let already = ts
        .waiting_for_usage
        .as_ref()
        .is_some_and(|m| m.harness == marker.harness && m.model == marker.model);
    if already {
        if let Some(existing) = ts.waiting_for_usage.as_mut() {
            existing.resume_at_epoch_secs = marker.resume_at_epoch_secs;
        }
        return Ok(());
    }
    let state_id = ts.state_machine.current_state().id.clone();
    ts.waiting_for_usage = Some(marker);
    let message = rec(
        workspace_root,
        "usage_waiting",
        &[
            ("ticket_id", ticket_id.to_string()),
            (
                "wait_until",
                usage_wait_until(
                    workspace_root,
                    wait.resume_at_epoch_secs,
                    wait.next_probe_at_epoch_secs,
                )
                .to_string(),
            ),
            ("pair", wait.pair.label().to_string()),
            ("reason", truncate_output(&wait.reason, 300).to_string()),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket_id,
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .state(state_id.clone())
        .meta("outcome", "waiting_for_usage")
        .meta("harness", wait.pair.harness.clone())
        .meta("model", wait.pair.model.clone())
        .meta(
            "resume_at_epoch_secs",
            wait.resume_at_epoch_secs
                .map(serde_json::Value::from)
                .unwrap_or(serde_json::Value::Null),
        ),
    );
    let mut event = info_event(Some(ticket_id), "usage_wait", message);
    event.state = Some(state_id);
    event.model = Some(wait.pair.model.clone());
    event.agent = Some(AgentUse::new(&wait.pair, false));
    record_event(workspace_root, rs, event)
}

/// Take a ticket out of the waiting-for-usage condition.
fn clear_ticket_waiting(rs: &mut RunState, ticket_id: &str) {
    for entry in rs.waiting_for_usage.iter_mut() {
        entry.tickets.retain(|t| t != ticket_id);
    }
    if let Some(ts) = rs.tickets.get_mut(ticket_id) {
        ts.waiting_for_usage = None;
    }
}

/// Probe every exhausted pair whose probe is due, mark recovered pairs available again, and block
/// what has waited longer than `[runner].max_usage_wait_secs`.
fn service_usage_waits(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    registry: &dyn HarnessRegistry,
    state_lock: &Mutex<(RunState, TicketDag)>,
    stop: &StopSignal<'_>,
) -> Result<(), RunnerError> {
    let runner_cfg = config.runner_config();
    let due: Vec<UsageWait> = {
        let mut guard = lock_state(state_lock);
        let now = now_epoch_secs();
        let due: Vec<UsageWait> = guard
            .0
            .waiting_for_usage
            .iter()
            .filter(|w| now >= w.next_probe_at_epoch_secs)
            .cloned()
            .collect();
        // Claim the probes: the scheduler and every worker call this, and one probe is enough.
        for wait in guard.0.waiting_for_usage.iter_mut() {
            if now >= wait.next_probe_at_epoch_secs {
                wait.next_probe_at_epoch_secs = now + 60;
            }
        }
        due
    };
    for wait in due {
        if stop.requested() {
            return Ok(());
        }
        // A configured endpoint has a free liveness probe; anything else gets the cheapest real
        // call the harness can make.
        let is_endpoint = config
            .models_config()
            .resolve_endpoint(&wait.pair.model)
            .is_some();
        let (available, resume_at, detail) = if is_endpoint {
            match registry.adapter(&wait.pair.harness) {
                Ok(adapter) => {
                    let report = crate::harness::check_model_endpoint(
                        workspace_root,
                        config,
                        &wait.pair.model,
                        adapter.as_ref(),
                        &crate::harness::CurlHttpProbeClient::default(),
                    );
                    (report.ok, None, report.message)
                }
                Err(err) => (false, None, err.to_string()),
            }
        } else {
            let probe = probe_pair(registry, workspace_root, &wait.pair, PHASE_USAGE_PROBE);
            account_probe(state_lock, &probe);
            let detail = tail_output(&format!("{}\n{}", probe.stderr, probe.stdout), 300);
            (probe.succeeded(), probe.resume_at_epoch_secs, detail)
        };
        if shutdown_requested() {
            return Ok(());
        }
        let mut guard = lock_state(state_lock);
        let (ref mut rs, _) = *guard;
        let now = now_epoch_secs();
        let Some(pos) = rs
            .waiting_for_usage
            .iter()
            .position(|w| w.pair == wait.pair)
        else {
            continue;
        };
        if available {
            let entry = rs.waiting_for_usage.remove(pos);
            for ticket_id in &entry.tickets {
                if let Some(ts) = rs.tickets.get_mut(ticket_id) {
                    ts.waiting_for_usage = None;
                }
            }
            let message = rec(
                workspace_root,
                "usage_available",
                &[
                    ("pair", entry.pair.label().to_string()),
                    (
                        "waited_secs",
                        now.saturating_sub(entry.since_epoch_secs).to_string(),
                    ),
                ],
            );
            for ticket_id in entry.tickets.iter().filter(|t| rs.tickets.contains_key(*t)) {
                post_board(
                    workspace_root,
                    BoardEntry::new(
                        ticket_id.clone(),
                        BoardKind::Comment,
                        ORCHESTRATOR_ROLE,
                        message.clone(),
                    )
                    .meta("outcome", "usage_available")
                    .meta("harness", entry.pair.harness.clone())
                    .meta("model", entry.pair.model.clone()),
                );
            }
            let mut event = info_event(None, "usage_wait", message);
            event.model = Some(entry.pair.model.clone());
            event.agent = Some(AgentUse::new(&entry.pair, false));
            record_event(workspace_root, rs, event)?;
        } else {
            let entry = &mut rs.waiting_for_usage[pos];
            entry.probes += 1;
            if let Some(at) = resume_at {
                entry.resume_at_epoch_secs = Some(at);
            }
            entry.next_probe_at_epoch_secs = entry
                .resume_at_epoch_secs
                .filter(|at| *at > now)
                .unwrap_or_else(|| {
                    now + probe_delay_secs(&runner_cfg.usage_probe_secs, entry.probes).max(1)
                });
            let message = format!(
                "{} is still out of usage (probe {}); waiting {}: {}",
                entry.pair.label(),
                entry.probes,
                usage_wait_until(
                    workspace_root,
                    entry.resume_at_epoch_secs,
                    entry.next_probe_at_epoch_secs
                ),
                detail
            );
            let pair = entry.pair.clone();
            let mut event = info_event(None, "usage_wait", message);
            event.model = Some(pair.model.clone());
            event.agent = Some(AgentUse::new(&pair, false));
            record_event(workspace_root, rs, event)?;
        }
        rs.updated_at_epoch_secs = now;
        save_run_state(workspace_root, rs)?;
    }
    // Past the longest allowed wait: what waits on the pair blocks for a human.
    let mut guard = lock_state(state_lock);
    let (ref mut rs, ref mut dag) = *guard;
    let now = now_epoch_secs();
    let mut changed = false;
    for idx in 0..rs.waiting_for_usage.len() {
        let wait = rs.waiting_for_usage[idx].clone();
        if wait.gave_up
            || now.saturating_sub(wait.since_epoch_secs) < runner_cfg.max_usage_wait_secs
        {
            continue;
        }
        rs.waiting_for_usage[idx].gave_up = true;
        rs.waiting_for_usage[idx].tickets.clear();
        changed = true;
        let reason = usage_give_up_reason(workspace_root, &wait, runner_cfg.max_usage_wait_secs);
        for ticket_id in &wait.tickets {
            let waiting = rs.tickets.get(ticket_id).is_some_and(|ts| {
                ts.waiting_for_usage.is_some()
                    && matches!(
                        ts.status,
                        TicketStatus::Queued | TicketStatus::InProgress | TicketStatus::InQa
                    )
            });
            if !waiting {
                continue;
            }
            post_board(
                workspace_root,
                BoardEntry::new(
                    ticket_id.clone(),
                    BoardKind::Comment,
                    ORCHESTRATOR_ROLE,
                    rec(
                        workspace_root,
                        "blocked_usage",
                        &[("reason", reason.to_string())],
                    ),
                )
                .meta("outcome", "blocked")
                .meta("escalation_kind", "harness_unavailable"),
            );
            let mut event = info_event(Some(ticket_id), "escalation", reason.clone());
            if let Some(ts) = rs.tickets.get_mut(ticket_id) {
                ts.status = TicketStatus::Blocked;
                ts.waiting_for_usage = None;
                ts.escalation = Some(EscalationRecord {
                    ticket_id: ticket_id.clone(),
                    kind: "harness_unavailable".into(),
                    target_planning_state: None,
                    reason: reason.clone(),
                    resolved: false,
                    resolution_note: None,
                });
                event.state = Some(ts.state_machine.current_state().id.clone());
            }
            if let Some(ticket) = dag.tickets.iter_mut().find(|t| &t.id == ticket_id) {
                ticket.status = TicketStatus::Blocked;
            }
            event.agent = Some(AgentUse::new(&wait.pair, false));
            record_event(workspace_root, rs, event)?;
        }
    }
    if changed {
        rs.updated_at_epoch_secs = now;
        save_run_state(workspace_root, rs)?;
        dag.save_to_file(dag_path)?;
    }
    Ok(())
}

/// Role under which availability probes and limit cross-checks are counted.
pub const PROBE_ROLE: &str = "probe";

/// Count a probe or cross-check call in the usage totals (role `probe`).
fn account_probe(state_lock: &Mutex<(RunState, TicketDag)>, probe: &crate::agents::ProbeResult) {
    if let Some(usage) = probe.usage.as_ref() {
        let agent = AgentUse {
            harness: probe.harness.clone(),
            model: probe.model.clone(),
            fallback: false,
        };
        accumulate_usage(&mut lock_state(state_lock).0, &agent, PROBE_ROLE, usage);
    }
}

/// A tool the plan needs and whether it is installed (`prism doctor`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrerequisiteStatus {
    pub name: String,
    pub check: String,
    pub install_hint: String,
    pub present: bool,
    /// Tail of the check's output when it failed.
    pub detail: String,
}

/// Run every prerequisite check of the plan in the workspace.
pub fn check_prerequisites<C: CommandRunner + ?Sized>(
    workspace_root: &Path,
    dag: &TicketDag,
    command_runner: &C,
) -> Vec<PrerequisiteStatus> {
    dag.prerequisites
        .iter()
        .filter(|p| !p.name.trim().is_empty())
        .map(|p| {
            let (present, detail) = if p.check.trim().is_empty() {
                (true, String::new())
            } else {
                let log = run_entry(command_runner, p.check.trim(), workspace_root);
                (
                    log.success,
                    tail_output(&format!("{}\n{}", log.stdout, log.stderr), 300),
                )
            };
            PrerequisiteStatus {
                name: p.name.trim().to_string(),
                check: p.check.trim().to_string(),
                install_hint: p.install_hint.trim().to_string(),
                present,
                detail: if present { String::new() } else { detail },
            }
        })
        .collect()
}

/// `prism doctor` for a workspace: the prerequisite checks of its plan, run with the shell.
pub fn doctor(workspace_root: &Path) -> Result<Vec<PrerequisiteStatus>, RunnerError> {
    let dag = TicketDag::load_from_file(default_dag_path(workspace_root))?;
    if let Ok(config) = PrismConfig::load_from_file(workspace_root.join("prism.config.toml")) {
        crate::process_util::set_command_timeout_secs(
            config.runner_config().command_timeout_secs.unwrap_or(0),
        );
    }
    Ok(check_prerequisites(
        workspace_root,
        &dag,
        &ShellCommandRunner,
    ))
}

/// Plain-language report of what is missing (empty when nothing is).
pub fn describe_missing_prerequisites(statuses: &[PrerequisiteStatus]) -> String {
    statuses
        .iter()
        .filter(|s| !s.present)
        .map(|s| {
            if s.install_hint.is_empty() {
                format!(
                    "- {} is not installed (checked with `{}`).",
                    s.name, s.check
                )
            } else {
                format!("- {} is not installed. {}", s.name, s.install_hint)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Marker a worktree gets once the plan's setup commands ran in it (never committed).
const SETUP_MARKER_REL: &str = ".prism/state/setup-done";

/// Run the plan's setup commands in `dir` unless exactly these commands already ran there.
/// Returns the logs, or the log of the command that failed.
#[allow(clippy::result_large_err)]
fn run_setup_commands<C: CommandRunner + ?Sized>(
    command_runner: &C,
    commands: &[String],
    dir: &Path,
    tracker: Option<&CommandTracker<'_>>,
) -> Result<Vec<CommandExecutionLog>, CommandExecutionLog> {
    let commands: Vec<&str> = commands
        .iter()
        .map(|c| c.trim())
        .filter(|c| !c.is_empty())
        .collect();
    if commands.is_empty() {
        return Ok(Vec::new());
    }
    let marker = dir.join(SETUP_MARKER_REL);
    let fingerprint = commands.join("\n");
    if std::fs::read_to_string(&marker).is_ok_and(|done| done == fingerprint) {
        return Ok(Vec::new());
    }
    let mut logs = Vec::new();
    for command in commands {
        let log = match tracker {
            Some(t) => t.run(command_runner, command, dir),
            None => run_entry(command_runner, command, dir),
        };
        if !log.success {
            return Err(log);
        }
        logs.push(log);
    }
    if let Some(parent) = marker.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&marker, fingerprint);
    Ok(logs)
}

/// True when setup ran in `dir` for a different list of commands than `commands` (another ticket
/// registered setup commands since). A worktree that never ran setup is not stale.
fn setup_marker_is_stale(dir: &Path, commands: &[String]) -> bool {
    let Ok(done) = std::fs::read_to_string(dir.join(SETUP_MARKER_REL)) else {
        return false;
    };
    let fingerprint = commands
        .iter()
        .map(|c| c.trim())
        .filter(|c| !c.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    !fingerprint.is_empty() && done != fingerprint
}

fn setup_failed_reason(workspace_root: &Path, log: &CommandExecutionLog, place: &str) -> String {
    render_note(
        workspace_root,
        "reasons/setup-failed",
        &PromptData::new()
            .flag("timed_out", log.timed_out_after_secs.is_some())
            .set("command", log.command.clone())
            .set("exit_code", log_exit_text(workspace_root, log))
            .set("where", place)
            .set("output", command_output_note(workspace_root, log)),
    )
}

// ---------------------------------------------------------------------------------------------
// Project scaffold step
// ---------------------------------------------------------------------------------------------

/// The commit that holds the scaffold `id`, with the content hash in its message: `(sha, hash)`.
fn find_scaffold_commit(root: &Path, id: &str) -> Option<(String, String)> {
    let subject = format!("{}{id}", crate::scaffold::SCAFFOLD_COMMIT_PREFIX);
    let grep = format!("--grep={subject}");
    let log = run_git_in(
        root,
        &[
            "log",
            "--fixed-strings",
            &grep,
            "--format=%H%x1f%s%x1f%b%x1e",
        ],
    )
    .ok()?;
    log.split('\x1e').find_map(|record| {
        let mut parts = record.trim_start_matches('\n').splitn(3, '\x1f');
        let sha = parts.next()?.trim();
        if parts.next()?.trim() != subject {
            return None;
        }
        let hash = parts
            .next()
            .unwrap_or_default()
            .lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix(crate::scaffold::SCAFFOLD_HASH_TRAILER)
            })
            .unwrap_or_default()
            .trim()
            .to_string();
        (!sha.is_empty()).then(|| (sha.to_string(), hash))
    })
}

/// `git status` entries (`"XY path"`), untracked files listed one by one.
fn git_status_entries(root: &Path) -> Result<Vec<String>, RunnerError> {
    let out = run_git_in(
        root,
        &["status", "--porcelain", "-z", "--untracked-files=all"],
    )?;
    let mut entries = Vec::new();
    let mut parts = out.split('\0').filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        if entry.len() > 3 && matches!(entry.as_bytes()[0], b'R' | b'C') {
            parts.next();
        }
        entries.push(entry.to_string());
    }
    Ok(entries)
}

/// Add the patterns the scaffold and the plan name to `.gitignore` when they are not there.
fn ensure_gitignore_patterns(root: &Path, patterns: &[String]) {
    let path = root.join(".gitignore");
    let current = std::fs::read_to_string(&path).unwrap_or_default();
    let have: HashSet<&str> = current.lines().map(str::trim).collect();
    let missing: Vec<&String> = patterns
        .iter()
        .filter(|p| !p.trim().is_empty() && !have.contains(p.trim()))
        .collect();
    if missing.is_empty() {
        return;
    }
    let mut text = current.clone();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("\n# Generated by the project scaffold\n");
    for pattern in missing {
        text.push_str(pattern.trim());
        text.push('\n');
    }
    let _ = std::fs::write(&path, text);
}

/// Undo what a failed scaffold left in the working tree: new files are removed, changed tracked
/// files restored.
fn rollback_scaffold(root: &Path, before: &[String]) {
    let Ok(after) = git_status_entries(root) else {
        return;
    };
    for entry in after.iter().filter(|e| !before.contains(e)) {
        let path = &entry[3..];
        if entry.starts_with("??") {
            let full = root.join(path);
            let _ = std::fs::remove_file(&full);
            let mut parent = full.parent().map(Path::to_path_buf);
            while let Some(dir) = parent {
                if dir == root || std::fs::remove_dir(&dir).is_err() {
                    break;
                }
                parent = dir.parent().map(Path::to_path_buf);
            }
        } else {
            let _ = run_git_in(root, &["checkout", "HEAD", "--", path]);
        }
    }
}

/// Block the run because the scaffold could not be generated: a board entry, an event of type
/// `scaffold_failed` and the status `Blocked`. Returns true.
fn block_on_scaffold(
    workspace_root: &Path,
    rs: &mut RunState,
    id: &str,
    problem: &str,
    output: &str,
) -> Result<bool, RunnerError> {
    let reason = render_note(
        workspace_root,
        "reasons/scaffold-failed",
        &PromptData::new()
            .set("scaffold", id)
            .set("problem", problem)
            .set("output", last_lines(output, OUTPUT_TAIL_LINES)),
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            crate::board::GENERAL_SUBJECT,
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            rec(
                workspace_root,
                "scaffold_failed",
                &[
                    ("scaffold", id.to_string()),
                    ("problem", problem.to_string()),
                ],
            ),
        )
        .meta("outcome", "scaffold_failed")
        .meta("kind", "scaffold_failed")
        .meta("scaffold", id),
    );
    record_event(
        workspace_root,
        rs,
        info_event(None, "scaffold_failed", reason),
    )?;
    rs.status = RunStatus::Blocked;
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs)?;
    Ok(true)
}

/// The deterministic step before any agent work: when the plan names a scaffold and its commit
/// is not on the integration branch yet, render it, run its commands, commit the result as
/// `chore(scaffold): <id>` and record it on the board, in the events and for the configuration
/// fingerprint. Returns true when the run is blocked (`scaffold_failed`): nothing of a failed
/// attempt is kept.
fn run_scaffold_step<C: CommandRunner + Sync>(
    workspace_root: &Path,
    dag: &TicketDag,
    rs: &mut RunState,
    command_runner: &C,
    prerequisites: &[PrerequisiteStatus],
) -> Result<bool, RunnerError> {
    let Some(choice) = dag.scaffold.as_ref() else {
        return Ok(false);
    };
    let id = choice.id.as_str();
    if let Some((commit, hash)) = find_scaffold_commit(workspace_root, id) {
        let _ = crate::scaffold::write_record(
            workspace_root,
            &crate::scaffold::ScaffoldRecord {
                id: id.to_string(),
                hash: hash.clone(),
                commit: commit.clone(),
            },
        );
        record_event(
            workspace_root,
            rs,
            info_event(
                None,
                "scaffold",
                rec(
                    workspace_root,
                    "scaffold_present",
                    &[
                        ("scaffold", id.to_string()),
                        ("commit", commit),
                        ("hash", hash),
                    ],
                ),
            ),
        )?;
        return Ok(false);
    }
    let scaffold = match crate::scaffold::load(workspace_root, id) {
        Ok(s) => s,
        Err(e) => return block_on_scaffold(workspace_root, rs, id, &e.to_string(), ""),
    };
    let params = match crate::scaffold::resolve_choice(&scaffold, choice) {
        Ok(p) => p,
        Err(e) => return block_on_scaffold(workspace_root, rs, id, &e.to_string(), ""),
    };
    let before = git_status_entries(workspace_root)?;
    // Listed as a running step while the scaffold's commands run, so status shows it.
    rs.active_steps
        .push(ActiveStep::command("scaffold", "scaffold step", Some(id)));
    let _ = save_run_state(workspace_root, rs);
    let applied = crate::scaffold::apply(&scaffold, &params, workspace_root, command_runner);
    rs.active_steps.retain(|a| a.ticket_id != "scaffold");
    let _ = save_run_state(workspace_root, rs);
    let report = match applied {
        Ok(report) => report,
        Err(err) => {
            rollback_scaffold(workspace_root, &before);
            let mut output = String::new();
            let mut problem = err.to_string();
            if let crate::scaffold::ScaffoldError::Command {
                command,
                exit,
                output: out,
            } = &err
            {
                problem = format!("the command `{command}` failed (exit {exit}).");
                output = out.clone();
                let missing = describe_missing_prerequisites(prerequisites);
                if !missing.is_empty() {
                    output.push_str(&format!("\nTools that are not installed:\n{missing}"));
                }
            }
            return block_on_scaffold(workspace_root, rs, id, &problem, &output);
        }
    };
    let mut patterns = crate::scaffold::plan_defaults(&scaffold, &params)
        .map(|d| d.ignore_patterns)
        .unwrap_or_default();
    patterns.extend(dag.ignore_patterns.iter().cloned());
    ensure_gitignore_patterns(workspace_root, &patterns);
    let after = git_status_entries(workspace_root)?;
    let changed: Vec<String> = after
        .iter()
        .filter(|e| !before.contains(e))
        .map(|e| e[3..].to_string())
        .filter(|p| !p.starts_with(".prism/"))
        .collect();
    let committed = (|| -> Result<String, RunnerError> {
        if !changed.is_empty() {
            let mut args = vec!["add", "--"];
            args.extend(changed.iter().map(String::as_str));
            run_git_in(workspace_root, &args)?;
        }
        let subject = format!("{}{id}", crate::scaffold::SCAFFOLD_COMMIT_PREFIX);
        let trailer = format!("{}{}", crate::scaffold::SCAFFOLD_HASH_TRAILER, report.hash);
        let has_identity = run_git_in(workspace_root, &["config", "user.name"])
            .is_ok_and(|n| !n.trim().is_empty());
        let mut args: Vec<&str> = Vec::new();
        if !has_identity {
            args.extend([
                "-c",
                "user.name=PRISM Orchestrator",
                "-c",
                "user.email=prism@local.dev",
            ]);
        }
        args.extend(["commit", "--allow-empty", "-m", &subject, "-m", &trailer]);
        run_git_in(workspace_root, &args)?;
        crate::gitread::head_sha(workspace_root, false).map_err(|stderr| RunnerError::Git {
            command: "git rev-parse HEAD".into(),
            stderr,
        })
    })();
    let commit = match committed {
        Ok(commit) => commit,
        Err(err) => {
            rollback_scaffold(workspace_root, &before);
            return block_on_scaffold(
                workspace_root,
                rs,
                id,
                "the generated project could not be committed.",
                &err.to_string(),
            );
        }
    };
    let _ = crate::scaffold::write_record(
        workspace_root,
        &crate::scaffold::ScaffoldRecord {
            id: id.to_string(),
            hash: report.hash.clone(),
            commit: commit.clone(),
        },
    );
    let message = rec(
        workspace_root,
        "scaffold_applied",
        &[
            ("scaffold", id.to_string()),
            ("commit", commit.clone()),
            ("hash", report.hash.clone()),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            crate::board::GENERAL_SUBJECT,
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .meta("outcome", "scaffold_applied")
        .meta("scaffold", id)
        .meta("hash", report.hash.clone())
        .meta("commit", commit),
    );
    record_event(workspace_root, rs, info_event(None, "scaffold", message))?;
    Ok(false)
}

/// List, on each wait entry, the milestone checks (`milestone:<id>`) and the planner (`planner`)
/// that wait for that pair, next to the tickets, so the wait is visible when no ticket waits.
fn annotate_usage_waits(
    config: &PrismConfig,
    rs: &mut RunState,
    dag: &TicketDag,
    max_replans: u32,
) {
    let mut subjects: Vec<(AgentPair, String)> = Vec::new();
    for milestone_id in eligible_milestone_ids(rs, dag) {
        if let AgentChoice::Wait { waiting_on } = choose_for(config, rs, &milestone_agent(config)) {
            subjects.push((waiting_on, milestone_subject(&milestone_id)));
        }
    }
    if planner_work_pending(rs, dag, max_replans) {
        if let AgentChoice::Wait { waiting_on } = choose_for(config, rs, &planner_agent(config)) {
            subjects.push((waiting_on, PLANNER_ROLE.to_string()));
        }
    }
    if acceptance::is_due(config, rs, dag) {
        if let AgentChoice::Wait { waiting_on } =
            choose_for(config, rs, &acceptance::acceptance_agent(config))
        {
            subjects.push((waiting_on, "acceptance".to_string()));
        }
    }
    for wait in rs.waiting_for_usage.iter_mut() {
        wait.tickets
            .retain(|t| t != PLANNER_ROLE && t != "acceptance" && !t.starts_with("milestone:"));
        for (pair, subject) in &subjects {
            if config.canonical_pair(pair) == config.canonical_pair(&wait.pair)
                && !wait.tickets.contains(subject)
            {
                wait.tickets.push(subject.clone());
            }
        }
    }
}

fn usage_give_up_reason(workspace_root: &Path, wait: &UsageWait, max_wait_secs: u64) -> String {
    rec(
        workspace_root,
        "reason_usage_gave_up",
        &[
            ("pair", wait.pair.label().to_string()),
            (
                "waited_secs",
                now_epoch_secs()
                    .saturating_sub(wait.since_epoch_secs)
                    .to_string(),
            ),
            ("max_wait_secs", max_wait_secs.to_string()),
            ("reason", truncate_output(&wait.reason, 400).to_string()),
        ],
    )
}

/// The agent of the milestone-scope state (role `milestone_e2e` unless the state says otherwise).
fn milestone_agent(config: &PrismConfig) -> ResolvedAgent {
    let state = config
        .state_machines
        .implementation
        .states
        .iter()
        .find(|s| s.is_milestone_scope());
    let role = state
        .map(|s| s.role_key())
        .filter(|r| r != "other")
        .unwrap_or_else(|| StateRole::MilestoneE2e.as_str().to_string());
    let default_model = state
        .and_then(|s| s.model.as_deref())
        .map(|m| resolve_role_model(config, m))
        .unwrap_or_else(|| config.resolve_model_alias("e2e_vision"));
    // Every milestone check is a high-stakes review when that role is configured.
    if state.is_none_or(|s| s.step_kind() != StepKind::Commands) {
        if let Some(agent) = crate::agents::resolve_high_stakes_agent(
            config,
            &default_model,
            state.and_then(|s| s.model.as_deref()),
        ) {
            return agent;
        }
    }
    resolve_role_agent(config, &role, &default_model)
}

/// The agent of the autonomous planner and of plan generation (role `planner`).
pub fn planner_agent(config: &PrismConfig) -> ResolvedAgent {
    resolve_role_agent(
        config,
        PLANNER_ROLE,
        &resolve_role_model(config, "planning"),
    )
}

/// Milestones whose end-to-end check could be dispatched right now.
fn eligible_milestone_ids(rs: &RunState, dag: &TicketDag) -> Vec<String> {
    let awaiting_replan: HashSet<&str> = rs
        .pending_milestone_replans
        .iter()
        .map(|r| r.milestone_id.as_str())
        .collect();
    dag.milestones
        .iter()
        .filter(|m| {
            !m.vision_e2e_passed
                && !awaiting_replan.contains(m.id.as_str())
                && !review::milestone_is_held(rs, &m.id)
                && dag.milestone_ready_for_e2e(m)
        })
        .map(|m| m.id.clone())
        .collect()
}

/// When the run should wake up if everything left to do is waiting for usage: the earliest
/// resume or probe time among the pairs that tickets, an eligible milestone check or the planner
/// are waiting for. `None` when nothing waits for usage.
fn usage_wake_time(
    config: &PrismConfig,
    rs: &RunState,
    dag: &TicketDag,
    max_replans: u32,
) -> Option<u64> {
    let mut pairs: Vec<AgentPair> = Vec::new();
    for ticket in &dag.tickets {
        if !matches!(
            ticket.status,
            TicketStatus::Queued | TicketStatus::InProgress | TicketStatus::InQa
        ) {
            continue;
        }
        if let Some(marker) = rs
            .tickets
            .get(&ticket.id)
            .and_then(|ts| ts.waiting_for_usage.as_ref())
        {
            pairs.push(AgentPair::new(marker.harness.clone(), marker.model.clone()));
        }
    }
    if !eligible_milestone_ids(rs, dag).is_empty() {
        if let AgentChoice::Wait { waiting_on } = choose_for(config, rs, &milestone_agent(config)) {
            pairs.push(waiting_on);
        }
    }
    if planner_work_pending(rs, dag, max_replans) {
        if let AgentChoice::Wait { waiting_on } = choose_for(config, rs, &planner_agent(config)) {
            pairs.push(waiting_on);
        }
    }
    if acceptance::is_due(config, rs, dag) {
        if let AgentChoice::Wait { waiting_on } =
            choose_for(config, rs, &acceptance::acceptance_agent(config))
        {
            pairs.push(waiting_on);
        }
    }
    // Wake for the next probe, or for the moment the longest allowed wait runs out.
    let max_wait = config.runner_config().max_usage_wait_secs;
    pairs
        .iter()
        .filter_map(|pair| find_usage_wait(config, rs, pair))
        .filter(|wait| !wait.gave_up)
        .map(|wait| {
            wait.next_probe_at_epoch_secs
                .min(wait.since_epoch_secs.saturating_add(max_wait))
        })
        .min()
}

/// Sleep until `wake_epoch_secs`, waking early on a pause or shutdown request or when another
/// process puts a request in the inbox.
fn sleep_until_wake(workspace_root: &Path, wake_epoch_secs: u64, stop: &StopSignal<'_>) {
    let inbox = inbox_path(workspace_root);
    while !stop.requested() && now_epoch_secs() < wake_epoch_secs {
        if std::fs::metadata(&inbox).is_ok_and(|m| m.len() > 0) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Deterministic parallel DAG execution orchestrator with crash recovery,
/// `required_commands` enforcement, escalation pause/resume, and two-tier visual verification.
///
/// `adapter` answers for every harness a role names. Runs that really dispatch to several
/// harnesses use [`run_orchestrator_with_registry`].
pub fn run_orchestrator<A, C>(
    workspace_root: &Path,
    options: &RunnerOptions,
    adapter: &A,
    command_runner: &C,
) -> Result<RunState, RunnerError>
where
    A: HarnessAdapter + Sync,
    C: CommandRunner + Sync,
{
    run_orchestrator_with_registry(
        workspace_root,
        options,
        &SingleAdapterRegistry(adapter),
        command_runner,
    )
}

/// How often an idle scheduler wakes to apply inbox requests while workers run.
const POOL_POLL: Duration = Duration::from_millis(200);
/// Least time between two starts of the planner job (or of the milestone job), so a job that
/// ends without changing anything cannot spin the scheduler.
const POOL_JOB_COOLDOWN: Duration = Duration::from_millis(300);

/// What a pool thread reports when it ends.
enum PoolDone {
    Ticket(String, std::thread::Result<Result<(), RunnerError>>),
    Planner(std::thread::Result<Result<(), RunnerError>>),
    Milestones(std::thread::Result<Result<(), RunnerError>>),
}

/// The scheduler's view of its pool (this thread only).
#[derive(Default)]
struct PoolState {
    /// Tickets with a worker running.
    active: HashSet<String>,
    planner_running: bool,
    milestone_running: bool,
    last_planner_spawn: Option<std::time::Instant>,
    last_milestone_spawn: Option<std::time::Instant>,
}

impl PoolState {
    fn busy(&self) -> bool {
        !self.active.is_empty() || self.planner_running || self.milestone_running
    }

    fn planner_cooled_down(&self) -> bool {
        self.last_planner_spawn
            .is_none_or(|t| t.elapsed() >= POOL_JOB_COOLDOWN)
    }

    fn milestone_cooled_down(&self) -> bool {
        self.last_milestone_spawn
            .is_none_or(|t| t.elapsed() >= POOL_JOB_COOLDOWN)
    }
}

/// Whether `agent`'s pair is out of usage with no usable fallback, and the wait has not yet
/// been given up on (a give-up still needs a pass to hand the work to a person).
fn agent_waits_for_usage(config: &PrismConfig, rs: &RunState, agent: &ResolvedAgent) -> bool {
    match choose_for(config, rs, agent) {
        AgentChoice::Wait { waiting_on } => {
            !find_usage_wait(config, rs, &waiting_on).is_some_and(|w| w.gave_up)
        }
        AgentChoice::Run { .. } => false,
    }
}

/// [`agent_waits_for_usage`] for the milestone check (a `commands` step needs no agent).
fn milestone_check_waits_for_usage(config: &PrismConfig, rs: &RunState) -> bool {
    let is_commands_step = config
        .state_machines
        .implementation
        .states
        .iter()
        .find(|s| s.is_milestone_scope())
        .is_some_and(|s| s.step_kind() == StepKind::Commands);
    !is_commands_step && agent_waits_for_usage(config, rs, &milestone_agent(config))
}

/// Account for a pool thread that ended. A failing or panicking ticket worker blocks only its own
/// ticket; the other tickets keep going. A failing planner or milestone job ends the run.
fn handle_pool_done(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    pool: &mut PoolState,
    done: PoolDone,
) -> Result<(), RunnerError> {
    match done {
        PoolDone::Ticket(ticket_id, result) => {
            pool.active.remove(&ticket_id);
            lock_state(state_lock).0.in_flight.remove(&ticket_id);
            match result {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    block_ticket_after_worker_failure(
                        workspace_root,
                        dag_path,
                        state_lock,
                        &ticket_id,
                        "worker_error",
                        &rec(
                            workspace_root,
                            "reason_worker_error",
                            &[
                                ("ticket_id", ticket_id.to_string()),
                                ("error", tail_output(&err.to_string(), 1500).to_string()),
                            ],
                        ),
                    )?;
                }
                Err(payload) => {
                    block_ticket_after_worker_failure(
                        workspace_root,
                        dag_path,
                        state_lock,
                        &ticket_id,
                        "worker_panic",
                        &rec(
                            workspace_root,
                            "reason_worker_panic",
                            &[
                                ("ticket_id", ticket_id.to_string()),
                                (
                                    "panic_message",
                                    truncate_output(&panic_message(payload.as_ref()), 1000)
                                        .to_string(),
                                ),
                            ],
                        ),
                    )?;
                }
            }
            Ok(())
        }
        PoolDone::Planner(result) => {
            pool.planner_running = false;
            job_result("planner pass", result)
        }
        PoolDone::Milestones(result) => {
            pool.milestone_running = false;
            job_result("milestone check", result)
        }
    }
}

fn job_result(
    what: &str,
    result: std::thread::Result<Result<(), RunnerError>>,
) -> Result<(), RunnerError> {
    match result {
        Ok(result) => result,
        Err(payload) => Err(RunnerError::TicketAction(format!(
            "the {what} panicked: {}",
            panic_message(payload.as_ref())
        ))),
    }
}

/// [`run_orchestrator`] with a registry that builds one adapter per harness on demand, so
/// different roles can run on different harnesses within one run.
pub fn run_orchestrator_with_registry<C>(
    workspace_root: &Path,
    options: &RunnerOptions,
    registry: &dyn HarnessRegistry,
    command_runner: &C,
) -> Result<RunState, RunnerError>
where
    C: CommandRunner + Sync,
{
    if options.max_parallel == 0 {
        return Err(RunnerError::InvalidMaxParallel);
    }

    // Exclusive for the whole run; released by RAII on every exit path (including `?` and panics).
    let _run_lock = RunLock::acquire(workspace_root)?;
    // Opening the workspace for a run: prompt and agent files that are missing or empty are
    // written from their factory defaults (existing files are never touched). From here on a
    // dispatch only ever reads the files on disk.
    let populated_prompt_files = crate::prompts::ensure_files(workspace_root);
    // Factory scaffolds are filled in the same way (a missing file is written, none is replaced).
    let _ = crate::scaffold::ensure_files(workspace_root);
    let _ = crate::design::ensure_files(workspace_root);
    let _ = crate::workflow::ensure_files(workspace_root);
    // Untouched older factory files were upgraded in place; the run says which.
    let upgraded_factory_files = crate::factory_files::take_upgraded(workspace_root);
    let pruned_factory_templates = crate::factory_files::take_pruned(workspace_root);
    crate::prompts::reset_reported(workspace_root);
    let _ = crate::prompts::take_notices(workspace_root);
    // Keep the ticket board small enough to read on every dispatch (old entries are archived).
    let _ = compact_board(workspace_root);

    let config_path = options
        .config_path
        .clone()
        .unwrap_or_else(|| workspace_root.join("prism.config.toml"));
    let mut config = PrismConfig::load_from_file(&config_path)?;
    config.run_cap().map_err(RunnerError::InvalidRunCap)?;
    if let Some(cap) = options.max_run_usd {
        crate::config::RunCap::from_raw(Some(cap)).map_err(|e| {
            RunnerError::InvalidRunCap(e.replace("`[runner] max_run_usd = ", "`--max-usd "))
        })?;
    }
    crate::process_util::set_command_timeout_secs(
        config.runner_config().command_timeout_secs.unwrap_or(0),
    );
    configure_heavy(&config);
    // The add-on packs this project uses: trust is checked now, so a pack that is new or changed
    // raises its card at the start of the run (and nothing changes for a project without packs).
    let pack_alerts = crate::pack_run::open_run(workspace_root, &config);

    let dag_path = options
        .dag_path
        .clone()
        .unwrap_or_else(|| default_dag_path(workspace_root));
    let mut dag = TicketDag::load_from_file(&dag_path)?;

    // Command preflight: a `python` the computer does not have becomes `python3` (saved, so the
    // files say what runs); any other missing program is reported once below, before work starts.
    let mut launch_config = crate::launcher::LaunchConfig::load_from_workspace(workspace_root).ok();
    let preflight = crate::preflight::apply(
        &mut config,
        &mut dag,
        launch_config.as_mut(),
        &crate::preflight::search_path(),
    );
    let spec_files_changed = crate::preflight::rewrite_spec_files(
        workspace_root,
        &config.planning.spec_path,
        &crate::preflight::search_path(),
    );
    if preflight.changed_files() || spec_files_changed > 0 {
        let _ = config.save_to_file(&config_path);
        let _ = dag.save_to_file(&dag_path);
        if let Some(launch) = &launch_config {
            if let Ok(json) = serde_json::to_string_pretty(launch) {
                let _ = std::fs::write(
                    workspace_root.join(crate::launcher::LAUNCH_CONFIG_REL_PATH),
                    format!("{json}\n"),
                );
            }
        }
    }

    // Validate DAG structure + [models] policy before dispatching any agent
    let models_cfg = config.models_config();
    let catalog = resolve_model_catalog_cached_or_configured(workspace_root, &config);
    dag.validate_with_policy(&models_cfg, &catalog.effective_models)?;
    let flow_problems = config.state_machines.unknown_flow_problems(
        dag.tickets
            .iter()
            .map(|t| (t.id.as_str(), t.flow.as_deref())),
    );
    if !flow_problems.is_empty() {
        return Err(RunnerError::TicketAction(flow_problems.join("; ")));
    }

    // Crash recovery: resume from .prism/state/run-state.json if present, else initialize fresh
    let mut fresh_start = false;
    let run_state = match load_run_state(workspace_root)? {
        Some(mut recovered) => {
            reconcile_recovered_state(&mut recovered, &mut dag, &config)?;
            recovered.max_parallel = options.max_parallel;
            recovered.pause_requested = false;
            recovered.active_steps.clear();
            recovered.stopped = false;
            acceptance::reset_after_restart(workspace_root, &mut recovered);
            recovered.status = RunStatus::Running;
            recovered.updated_at_epoch_secs = now_epoch_secs();
            record_event(
                workspace_root,
                &mut recovered,
                info_event(
                    None,
                    "info",
                    "Resumed orchestrator run from persisted .prism/state/run-state.json.".into(),
                ),
            )?;
            recovered
        }
        None => {
            fresh_start = true;
            let mut fresh = init_run_state_from_workspace(
                workspace_root,
                &dag,
                &dag_path,
                &config,
                options.max_parallel,
            )?;
            fresh.status = RunStatus::Running;
            let started = info_event(
                None,
                "info",
                format!(
                    "Started parallel orchestrator run (max_parallel={}, domain_profile={}).",
                    fresh.max_parallel, fresh.domain_profile
                ),
            );
            record_event(workspace_root, &mut fresh, started)?;
            fresh
        }
    };

    let mut run_state = run_state;
    run_state.pack_alerts.clear();
    for alert in pack_alerts {
        run_state.pack_alerts.insert(alert.pack.clone(), alert);
    }
    if options.max_run_usd.is_some() {
        run_state.max_run_usd_override = options.max_run_usd;
    }
    save_run_state(workspace_root, &run_state)?;

    let worktree_mgr = WorktreeManager::new(workspace_root, &config.git.worktree_root);
    // A ticket waiting for a human needs its worktree; if that is gone, prepare it again.
    // One summary event when opening the workspace wrote prompt or role files, so a file the
    // user deleted is visibly back.
    if !populated_prompt_files.is_empty() {
        let message = rec(
            workspace_root,
            "prompts_populated_at_start",
            &[("files", populated_prompt_files.join(", "))],
        );
        post_board(
            workspace_root,
            BoardEntry::new(
                crate::board::GENERAL_SUBJECT,
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", "prompts_populated")
            .meta("files", populated_prompt_files.clone()),
        );
        record_event(
            workspace_root,
            &mut run_state,
            info_event(None, "info", message),
        )?;
    }
    if !pruned_factory_templates.is_empty() {
        let message = rec(
            workspace_root,
            "factory_templates_pruned_at_start",
            &[("files", pruned_factory_templates.join(", "))],
        );
        post_board(
            workspace_root,
            BoardEntry::new(
                crate::board::GENERAL_SUBJECT,
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", "factory_templates_pruned")
            .meta("files", pruned_factory_templates.clone()),
        );
        record_event(
            workspace_root,
            &mut run_state,
            info_event(None, "info", message),
        )?;
    }
    // Scratch folders and detached checkouts left by earlier runs (or crashes) are cleaned by the
    // same rule as at the end of a subject: a small residue is archived, the rest deleted.
    {
        let cleaned = clean_scratch(workspace_root, &config, Some(&dag), false, true);
        if !cleaned.sweep.folders.is_empty() || !cleaned.sweep.checkouts.is_empty() {
            let freed = cleaned.sweep.freed();
            let message = rec(
                workspace_root,
                "scratch_swept_at_start",
                &[
                    ("folders", cleaned.sweep.folders.len().to_string()),
                    ("checkouts", cleaned.sweep.checkouts.len().to_string()),
                    (
                        "freed",
                        format!("{} ({freed} bytes)", crate::scratch::human_bytes(freed)),
                    ),
                    (
                        "archived",
                        crate::scratch::human_bytes(cleaned.sweep.archived),
                    ),
                ],
            );
            post_board(
                workspace_root,
                BoardEntry::new(
                    crate::board::GENERAL_SUBJECT,
                    BoardKind::Comment,
                    ORCHESTRATOR_ROLE,
                    message.clone(),
                )
                .meta("outcome", "scratch_swept")
                .meta("freed_bytes", freed),
            );
            record_event(
                workspace_root,
                &mut run_state,
                info_event(None, "info", message),
            )?;
        }
    }
    if !upgraded_factory_files.is_empty() {
        let message = rec(
            workspace_root,
            "factory_files_upgraded_at_start",
            &[("files", upgraded_factory_files.join(", "))],
        );
        post_board(
            workspace_root,
            BoardEntry::new(
                crate::board::GENERAL_SUBJECT,
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", "factory_files_upgraded")
            .meta("files", upgraded_factory_files.clone()),
        );
        record_event(
            workspace_root,
            &mut run_state,
            info_event(None, "info", message),
        )?;
    }
    // Pre-run check: which of the plan's prerequisites are missing on this computer. Tickets
    // that need a missing one wait for the person; everything else proceeds.
    let prerequisite_statuses = check_prerequisites(workspace_root, &dag, command_runner);
    let missing_prerequisites: Vec<String> = prerequisite_statuses
        .iter()
        .filter(|s| !s.present)
        .map(|s| s.name.clone())
        .collect();
    run_state.missing_prerequisites = missing_prerequisites.clone();
    if !missing_prerequisites.is_empty() {
        record_event(
            workspace_root,
            &mut run_state,
            info_event(
                None,
                "warning",
                format!(
                    "Some tools this project needs are not installed; slices that need them wait for you, the rest proceeds:\n{}",
                    describe_missing_prerequisites(&prerequisite_statuses)
                ),
            ),
        )?;
    }
    // Preflight result: one card, once per run, before any agent works.
    if fresh_start && !preflight.is_clean() {
        let lines = preflight.describe().join("\n");
        let message = rec(workspace_root, "preflight_card", &[("lines", lines)]);
        post_board(
            workspace_root,
            BoardEntry::new(
                crate::board::GENERAL_SUBJECT,
                BoardKind::Decision,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", "preflight")
            .meta("kind", "preflight"),
        );
        record_event(
            workspace_root,
            &mut run_state,
            info_event(None, "warning", message),
        )?;
    }
    for ticket in dag.tickets.iter_mut() {
        // A ticket held for a tool that is installed now goes back into the queue.
        let held = run_state
            .tickets
            .get(&ticket.id)
            .is_some_and(|ts| !ts.missing_prerequisites.is_empty());
        if held {
            let still_missing = ticket
                .requires
                .iter()
                .any(|r| missing_prerequisites.contains(r));
            if !still_missing {
                if ticket.status == TicketStatus::AwaitingHuman {
                    ticket.status = TicketStatus::Queued;
                }
                if let Some(ts) = run_state.tickets.get_mut(&ticket.id) {
                    ts.missing_prerequisites.clear();
                    ts.status = ticket.status;
                }
            }
            continue;
        }
        let awaits_request = run_state
            .tickets
            .get(&ticket.id)
            .is_some_and(|ts| ts.awaiting_request.is_some());
        if ticket.status == TicketStatus::AwaitingHuman
            && !awaits_request
            && !worktree_mgr
                .worktree_path_for(&ticket.id)
                .is_ok_and(|p| p.is_dir())
        {
            ticket.status = TicketStatus::Queued;
            if let Some(ts) = run_state.tickets.get_mut(&ticket.id) {
                ts.status = TicketStatus::Queued;
                ts.worktree_path = None;
            }
        }
    }
    // The plan's scaffold is generated once, before any agent works; a failure blocks the run.
    if run_scaffold_step(
        workspace_root,
        &dag,
        &mut run_state,
        command_runner,
        &prerequisite_statuses,
    )? {
        return Ok(run_state);
    }
    let merge_lock = Mutex::new(());
    let state_lock = Mutex::new((run_state, dag));
    let inbox_pause = AtomicBool::new(false);
    let stop = StopSignal {
        pause_flag: options.pause_flag.as_ref(),
        inbox_pause: &inbox_pause,
    };

    // Worker pool: up to `max_parallel` tickets are active at all times. This thread schedules:
    // whenever a worker finishes it picks the next eligible ticket at once. The planner pass and
    // the milestone checks run as jobs of their own beside the workers (one of each at a time);
    // they mutate the state only under `state_lock`, and the planner never changes a ticket that
    // is in flight.
    let pool_result: Result<(), RunnerError> = std::thread::scope(|scope| {
        let (done_tx, done_rx) = std::sync::mpsc::channel::<PoolDone>();
        let mut pool = PoolState::default();
        let result = (|| -> Result<(), RunnerError> {
            let mut first_iteration = true;
            let mut last_usage_sleep_notice: Option<u64> = None;
            // When the run began waiting for a person, and for whom it last said so.
            let mut human_wait_since: Option<u64> = None;
            let mut last_human_wait_notice: Vec<String> = Vec::new();

            loop {
                // Results of the workers and jobs that finished since the last pass.
                while let Ok(done) = done_rx.try_recv() {
                    handle_pool_done(workspace_root, &dag_path, &state_lock, &mut pool, done)?;
                }
                // Single-writer rule: requests from other processes (resolve escalation, pause)
                // arrive through the inbox and are applied here to the in-memory state.
                apply_inbox_requests(
                    workspace_root,
                    &dag_path,
                    &config,
                    &state_lock,
                    &inbox_pause,
                    !first_iteration,
                )?;
                first_iteration = false;

                if stop.requested() {
                    // Workers see the stop themselves; wait until every one has wound down.
                    while pool.busy() {
                        match done_rx.recv() {
                            Ok(done) => handle_pool_done(
                                workspace_root,
                                &dag_path,
                                &state_lock,
                                &mut pool,
                                done,
                            )?,
                            Err(_) => break,
                        }
                    }
                    let mut guard = lock_state(&state_lock);
                    guard.0.pause_requested = true;
                    guard.0.stopped = shutdown_requested();
                    guard.0.status = RunStatus::Paused;
                    guard.0.updated_at_epoch_secs = now_epoch_secs();
                    save_run_state(workspace_root, &guard.0)?;
                    break;
                }

                {
                    let mut guard = lock_state(&state_lock);
                    flush_prompt_notices(workspace_root, &mut guard.0)?;
                }
                // Exhausted agent pairs: probe the ones that are due and release what recovered.
                service_usage_waits(
                    workspace_root,
                    &dag_path,
                    &config,
                    registry,
                    &state_lock,
                    &stop,
                )?;
                if stop.requested() {
                    continue;
                }

                // Commands that fail on the integration branch itself: after each merge (HEAD
                // moved) check them again; tickets waiting for the branch are requeued once
                // the command passes there.
                if !lock_state(&state_lock).0.base_broken.is_empty() {
                    base::recheck_base_broken(
                        workspace_root,
                        &dag_path,
                        &worktree_mgr,
                        command_runner,
                        &state_lock,
                    )?;
                }

                // Environment problems and decisions that wait for a person: one request each.
                human::raise_pending(
                    workspace_root,
                    &dag_path,
                    &state_lock,
                    config.runner_config().max_replans_per_subject > 0,
                    config.runner_config().auto_decide,
                    &config.planning.spec_path,
                )?;

                // Reviews held for the planner: a ticket whose fix tickets are verified goes back
                // to its review.
                if !lock_state(&state_lock).0.reviews.is_empty() {
                    review::release_reviews(workspace_root, &dag_path, &worktree_mgr, &state_lock)?;
                }

                // Spend cap for the whole run: once the recorded cost reaches it nothing new starts
                // (no planner pass, milestone check, ticket or acceptance round), what is in flight
                // finishes, and the run pauses with one card for a person.
                let cap_now = spend_cap_micro(&config, &lock_state(&state_lock).0);
                if let Some(cap) = cap_now {
                    let guard = lock_state(&state_lock);
                    if run_spent_micro(&guard.0) >= cap && !run_has_nothing_left(&config, &guard) {
                        drop(guard);
                        if pool.busy() {
                            if let Ok(done) = done_rx.recv_timeout(Duration::from_millis(50)) {
                                handle_pool_done(
                                    workspace_root,
                                    &dag_path,
                                    &state_lock,
                                    &mut pool,
                                    done,
                                )?;
                            }
                            continue;
                        }
                        let mut guard = lock_state(&state_lock);
                        pause_for_spend_cap(workspace_root, &config, &mut guard, cap)?;
                        break;
                    }
                }

                // Autonomous planner: a job beside the workers resolves planner-resolvable
                // blocked tickets and failed milestone end-to-end checks.
                if !pool.planner_running && pool.planner_cooled_down() {
                    let wanted = {
                        let guard = lock_state(&state_lock);
                        planner_work_pending(
                            &guard.0,
                            &guard.1,
                            config.runner_config().max_replans_per_subject,
                        ) && !agent_waits_for_usage(&config, &guard.0, &planner_agent(&config))
                    };
                    if wanted {
                        pool.planner_running = true;
                        pool.last_planner_spawn = Some(std::time::Instant::now());
                        let tx = done_tx.clone();
                        let (dag_p, cfg, models, wt_mgr, s_lock, stop_ref) = (
                            dag_path.as_path(),
                            &config,
                            &catalog.effective_models,
                            &worktree_mgr,
                            &state_lock,
                            &stop,
                        );
                        scope.spawn(move || {
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    run_planner_pass(
                                        workspace_root,
                                        dag_p,
                                        cfg,
                                        models,
                                        wt_mgr,
                                        registry,
                                        s_lock,
                                        stop_ref,
                                    )
                                }));
                            let _ = tx.send(PoolDone::Planner(result));
                        });
                    }
                }

                // Milestone checks: a job that takes a slot as soon as one is free and a
                // milestone's tickets are all verified, ahead of further tickets.
                if !pool.milestone_running
                    && pool.active.len() < options.max_parallel
                    && pool.milestone_cooled_down()
                {
                    let wanted = {
                        let guard = lock_state(&state_lock);
                        !eligible_milestone_ids(&guard.0, &guard.1).is_empty()
                            && !milestone_check_waits_for_usage(&config, &guard.0)
                    };
                    if wanted {
                        pool.milestone_running = true;
                        pool.last_milestone_spawn = Some(std::time::Instant::now());
                        let tx = done_tx.clone();
                        let (dag_p, cfg, wt_mgr, s_lock, stop_ref) = (
                            dag_path.as_path(),
                            &config,
                            &worktree_mgr,
                            &state_lock,
                            &stop,
                        );
                        scope.spawn(move || {
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    run_eligible_milestones(
                                        workspace_root,
                                        dag_p,
                                        cfg,
                                        wt_mgr,
                                        registry,
                                        command_runner,
                                        s_lock,
                                        stop_ref,
                                    )
                                }));
                            let _ = tx.send(PoolDone::Milestones(result));
                        });
                    }
                }

                // Free slots: the next tickets are picked now, whatever else is still running.
                let free = options
                    .max_parallel
                    .saturating_sub(pool.active.len() + usize::from(pool.milestone_running));

                // Determine the next tickets: resumed in-progress tickets + ready_tickets()
                // Determine next parallel batch: resumed in-progress tickets + ready_tickets()
                let batch: Vec<(Ticket, TicketRunState)> = if free == 0 {
                    Vec::new()
                } else {
                    let mut guard = lock_state(&state_lock);
                    let (ref mut rs, ref mut current_dag) = *guard;

                    // Scopes switched off since the last pass: their queued tickets wait.
                    let scopes_off = crate::scope::disabled_ids(workspace_root);
                    let mut selected_ids: Vec<String> = Vec::new();
                    let mut selected_set: HashSet<String> = HashSet::new();

                    // Tickets whose agent pair is out of usage with no usable fallback WAIT: they are
                    // not dispatched (so they burn no retries) and do not hold a worker slot.
                    let mut waiting: Vec<(String, AgentPair)> = Vec::new();
                    let mut not_waiting: Vec<String> = Vec::new();
                    if !rs.waiting_for_usage.is_empty()
                        || rs.tickets.values().any(|t| t.waiting_for_usage.is_some())
                    {
                        let ready: HashSet<&str> = current_dag
                            .ready_tickets_except(&scopes_off)
                            .iter()
                            .map(|t| t.id.as_str())
                            .collect();
                        for ticket in &current_dag.tickets {
                            if rs.in_flight.contains(&ticket.id) {
                                continue;
                            }
                            let schedulable = matches!(
                                ticket.status,
                                TicketStatus::InProgress | TicketStatus::InQa
                            ) || ready.contains(ticket.id.as_str());
                            if !schedulable {
                                continue;
                            }
                            let fresh;
                            let ts = match rs.tickets.get(&ticket.id) {
                                Some(ts) => ts,
                                None => {
                                    fresh = new_ticket_run_state(ticket, &config)?;
                                    &fresh
                                }
                            };
                            match ticket_agent_choice(&config, rs, ticket, ts) {
                                Some(AgentChoice::Wait { waiting_on })
                                    if find_usage_wait(&config, rs, &waiting_on)
                                        .is_some_and(|w| !w.gave_up) =>
                                {
                                    waiting.push((ticket.id.clone(), waiting_on));
                                }
                                _ => not_waiting.push(ticket.id.clone()),
                            }
                        }
                    }
                    for id in &not_waiting {
                        clear_ticket_waiting(rs, id);
                    }
                    // Tickets that need a tool this computer lacks are held as waiting-on-you.
                    if !rs.missing_prerequisites.is_empty() {
                        let ready: HashSet<String> = current_dag
                            .ready_tickets_except(&scopes_off)
                            .iter()
                            .map(|t| t.id.clone())
                            .collect();
                        let mut held: Vec<(String, Vec<String>)> = Vec::new();
                        for ticket in &current_dag.tickets {
                            if rs.in_flight.contains(&ticket.id) {
                                continue;
                            }
                            let schedulable = matches!(
                                ticket.status,
                                TicketStatus::InProgress | TicketStatus::InQa
                            ) || ready.contains(&ticket.id);
                            let missing: Vec<String> = ticket
                                .requires
                                .iter()
                                .filter(|r| rs.missing_prerequisites.contains(r))
                                .cloned()
                                .collect();
                            if schedulable && !missing.is_empty() {
                                held.push((ticket.id.clone(), missing));
                            }
                        }
                        for (id, missing) in held {
                            let Some(ticket) = current_dag.tickets.iter_mut().find(|t| t.id == id)
                            else {
                                continue;
                            };
                            if !rs.tickets.contains_key(&id) {
                                rs.tickets
                                    .insert(id.clone(), new_ticket_run_state(ticket, &config)?);
                            }
                            ticket.status = TicketStatus::AwaitingHuman;
                            let Some(ts) = rs.tickets.get_mut(&id) else {
                                continue;
                            };
                            ts.status = TicketStatus::AwaitingHuman;
                            ts.awaiting_approval = None;
                            let newly = ts.missing_prerequisites != missing;
                            ts.missing_prerequisites = missing.clone();
                            if newly {
                                let rows = current_dag
                                    .prerequisites
                                    .iter()
                                    .filter(|p| missing.contains(&p.name.trim().to_string()))
                                    .map(|p| {
                                        crate::prompts::row([
                                            ("name", p.name.trim().to_string()),
                                            ("install_hint", p.install_hint.trim().to_string()),
                                        ])
                                    })
                                    .collect();
                                let body = render_note(
                                    workspace_root,
                                    "board/missing-prerequisite",
                                    &PromptData::new()
                                        .set("ticket.id", id.clone())
                                        .rows("prerequisites", rows),
                                );
                                post_board(
                                    workspace_root,
                                    BoardEntry::new(
                                        id.clone(),
                                        BoardKind::Comment,
                                        ORCHESTRATOR_ROLE,
                                        body.clone(),
                                    )
                                    .meta("outcome", "missing_prerequisite")
                                    .meta("prerequisites", missing.clone()),
                                );
                                record_event(
                                    workspace_root,
                                    rs,
                                    info_event(Some(&id), "info", body),
                                )?;
                            }
                        }
                        rs.updated_at_epoch_secs = now_epoch_secs();
                        save_run_state(workspace_root, rs)?;
                        current_dag.save_to_file(&dag_path)?;
                    }
                    for (id, pair) in &waiting {
                        if !rs.tickets.contains_key(id) {
                            if let Some(ticket) = current_dag.tickets.iter().find(|t| &t.id == id) {
                                rs.tickets
                                    .insert(id.clone(), new_ticket_run_state(ticket, &config)?);
                            }
                        }
                        note_ticket_waiting(workspace_root, &config, rs, id, pair)?;
                    }
                    let waiting_ids: HashSet<&str> =
                        waiting.iter().map(|(id, _)| id.as_str()).collect();
                    if !waiting.is_empty() {
                        rs.updated_at_epoch_secs = now_epoch_secs();
                        save_run_state(workspace_root, rs)?;
                    }

                    // 1. Resumed in-progress / in-qa tickets without unresolved escalation
                    for ticket in &current_dag.tickets {
                        if selected_ids.len() >= free {
                            break;
                        }
                        if waiting_ids.contains(ticket.id.as_str())
                            || rs.in_flight.contains(&ticket.id)
                            || rs
                                .tickets
                                .get(&ticket.id)
                                .is_some_and(|ts| ts.waiting_for_base.is_some())
                            || review::ticket_is_held(rs, &ticket.id)
                        {
                            continue;
                        }
                        if matches!(ticket.status, TicketStatus::InProgress | TicketStatus::InQa) {
                            let is_paused_esc = rs
                                .tickets
                                .get(&ticket.id)
                                .and_then(|ts| ts.escalation.as_ref())
                                .map(|e| !e.resolved)
                                .unwrap_or(false);
                            if !is_paused_esc && selected_set.insert(ticket.id.clone()) {
                                selected_ids.push(ticket.id.clone());
                            }
                        }
                    }

                    // 2. Ready queued tickets whose dependencies are all Verified
                    for ready in current_dag.ready_tickets_except(&scopes_off) {
                        if selected_ids.len() >= free {
                            break;
                        }
                        if waiting_ids.contains(ready.id.as_str())
                            || rs.in_flight.contains(&ready.id)
                        {
                            continue;
                        }
                        if selected_set.insert(ready.id.clone()) {
                            selected_ids.push(ready.id.clone());
                        }
                    }

                    let mut items = Vec::new();
                    for id in selected_ids {
                        if let Some(ticket) = current_dag.tickets.iter_mut().find(|t| t.id == id) {
                            if ticket.status == TicketStatus::Queued {
                                ticket.status = TicketStatus::InProgress;
                            }
                            if !rs.tickets.contains_key(&id) {
                                rs.tickets
                                    .insert(id.clone(), new_ticket_run_state(ticket, &config)?);
                            }
                            let Some(ts) = rs.tickets.get_mut(&id) else {
                                continue;
                            };
                            ts.status = ticket.status;
                            rs.in_flight.insert(id.clone());
                            items.push((ticket.clone(), ts.clone()));
                        }
                    }

                    if !items.is_empty() {
                        rs.updated_at_epoch_secs = now_epoch_secs();
                        save_run_state(workspace_root, rs)?;
                        current_dag.save_to_file(&dag_path)?;
                    }
                    items
                };

                if batch.is_empty() {
                    if pool.busy() {
                        // Everything schedulable runs (or nothing is eligible yet): wait for a worker to
                        // finish, waking regularly to apply requests that arrive through the inbox.
                        human_wait_since = None;
                        last_human_wait_notice.clear();
                        if let Ok(done) = done_rx.recv_timeout(POOL_POLL) {
                            handle_pool_done(
                                workspace_root,
                                &dag_path,
                                &state_lock,
                                &mut pool,
                                done,
                            )?;
                        }
                        continue;
                    }
                    // Nothing runs and nothing is selectable. Check milestones once more before concluding
                    // (normally they were started as a job already).
                    run_eligible_milestones(
                        workspace_root,
                        &dag_path,
                        &config,
                        &worktree_mgr,
                        registry,
                        command_runner,
                        &state_lock,
                        &stop,
                    )?;
                    if stop.requested() {
                        continue;
                    }

                    let mut guard = lock_state(&state_lock);
                    let (ref mut rs, ref current_dag) = *guard;
                    let max_replans = config.runner_config().max_replans_per_subject;
                    // A milestone that just failed (or a ticket the planner can still resolve) gets its
                    // planner turn before the run concludes, unless the planner itself waits for usage.
                    let planner_waits = matches!(
                        choose_for(&config, rs, &planner_agent(&config)),
                        AgentChoice::Wait { .. }
                    );
                    if planner_work_pending(rs, current_dag, max_replans) && !planner_waits {
                        drop(guard);
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    // Every milestone passed: release acceptance uses the finished product before
                    // the run may complete (unless its agent waits for usage: then the wait below
                    // applies).
                    if acceptance::finish_with_scope_checks(
                        workspace_root,
                        &config,
                        rs,
                        current_dag,
                    )? {
                        continue;
                    }
                    if acceptance::is_due(&config, rs, current_dag)
                        && !agent_waits_for_usage(
                            &config,
                            rs,
                            &acceptance::acceptance_agent(&config),
                        )
                    {
                        drop(guard);
                        acceptance::run_step(
                            workspace_root,
                            &dag_path,
                            &config,
                            &worktree_mgr,
                            registry,
                            command_runner,
                            &state_lock,
                            &stop,
                        )?;
                        continue;
                    }
                    // Everything left to do is waiting for usage: the run stays alive and sleeps until
                    // the earliest resume or probe time instead of ending as blocked or paused.
                    annotate_usage_waits(&config, rs, current_dag, max_replans);
                    if let Some(wake) = usage_wake_time(&config, rs, current_dag, max_replans) {
                        if last_usage_sleep_notice != Some(wake) {
                            last_usage_sleep_notice = Some(wake);
                            let pairs = rs
                                .waiting_for_usage
                                .iter()
                                .filter(|w| !w.gave_up)
                                .map(|w| w.pair.label())
                                .collect::<Vec<_>>()
                                .join(", ");
                            record_event(
                        workspace_root,
                        rs,
                        info_event(
                            None,
                            "usage_wait",
                            format!(
                                "All remaining work is waiting for usage ({pairs}); the run stays alive and checks again at {}.",
                                format_epoch_utc(wake)
                            ),
                        ),
                    )?;
                            rs.status = RunStatus::Running;
                            rs.updated_at_epoch_secs = now_epoch_secs();
                            save_run_state(workspace_root, rs)?;
                        }
                        drop(guard);
                        sleep_until_wake(workspace_root, wake, &stop);
                        continue;
                    }
                    // Everything left waits for a person: stay alive and apply their answer when it
                    // arrives through the inbox (resolve, submit, approve, assign, comment), as with a
                    // usage wait. Tickets held for a missing tool are not answered that way.
                    let max_human_wait = config.runner_config().max_human_wait_secs;
                    let waiting_on_you = people_wait_list(rs, current_dag);
                    if !waiting_on_you.is_empty() && max_human_wait > 0 {
                        let since = *human_wait_since.get_or_insert_with(now_epoch_secs);
                        let deadline = since.saturating_add(max_human_wait);
                        if now_epoch_secs() < deadline {
                            if last_human_wait_notice != waiting_on_you {
                                last_human_wait_notice = waiting_on_you.clone();
                                let notice = rec(
                                    workspace_root,
                                    "human_wait_notice",
                                    &[
                                        ("waiting", waiting_on_you.join(", ")),
                                        ("until", format_epoch_utc(deadline)),
                                        ("wait", format_wait_secs(max_human_wait)),
                                    ],
                                );
                                // Unmistakable on the console of a `prism run` too, not only in
                                // the event log the app reads.
                                eprintln!("prism: {notice}");
                                record_event(
                                    workspace_root,
                                    rs,
                                    info_event(None, "human_wait", notice),
                                )?;
                            }
                            rs.status = RunStatus::Running;
                            rs.updated_at_epoch_secs = now_epoch_secs();
                            save_run_state(workspace_root, rs)?;
                            drop(guard);
                            sleep_until_wake(workspace_root, deadline, &stop);
                            continue;
                        }
                        let ended = format!(
                            "Nobody answered within [runner].max_human_wait_secs ({max_human_wait}s): the run ends as blocked. Waiting for you: {}. Answer, then `prism resume`.",
                            waiting_on_you.join(", ")
                        );
                        eprintln!("prism: {ended}");
                        record_event(workspace_root, rs, info_event(None, "info", ended))?;
                    }
                    // Blocked: something waits for a human (a blocked ticket, a subject the planner gave
                    // up on, or a failed milestone nobody re-planned).
                    let any_blocked = current_dag
                        .tickets
                        .iter()
                        .any(|t| t.status == TicketStatus::Blocked)
                        || !rs.needs_human.is_empty()
                        || !rs.base_broken.is_empty()
                        || rs.reviews.values().any(|r| !r.handled)
                        || acceptance::is_failed(rs)
                        || acceptance::waits_for_approval(rs).is_some()
                        || !rs.pending_milestone_replans.is_empty();
                    // Completed means everything: every ticket done AND every milestone passed its
                    // E2E AND release acceptance is over (or switched off).
                    let all_done = current_dag.all_tickets_done()
                        && current_dag.all_milestones_passed()
                        && !acceptance::is_open(&config, rs);
                    rs.status = if any_blocked {
                        RunStatus::Blocked
                    } else if all_done {
                        RunStatus::Completed
                    } else {
                        RunStatus::Paused
                    };
                    let at_gate = |id: &str| {
                        rs.tickets
                            .get(id)
                            .is_some_and(|ts| ts.awaiting_approval.is_some())
                    };
                    let approvals: Vec<&str> = current_dag
                        .tickets
                        .iter()
                        .filter(|t| t.status == TicketStatus::AwaitingHuman && at_gate(&t.id))
                        .map(|t| t.id.as_str())
                        .collect();
                    let awaiting: Vec<&str> = current_dag
                        .tickets
                        .iter()
                        .filter(|t| {
                            t.status == TicketStatus::AwaitingHuman
                                && !at_gate(&t.id)
                                && rs.tickets.get(&t.id).is_none_or(|ts| {
                                    ts.missing_prerequisites.is_empty()
                                        && ts.awaiting_request.is_none()
                                })
                        })
                        .map(|t| t.id.as_str())
                        .collect();
                    if !approvals.is_empty() {
                        let message = format!(
                    "Run {}: waiting for your approval on {}. Run `prism ticket approve <ticket_id> [--note \"...\"]` or `prism ticket reject <ticket_id> --note \"what to change\"`, then `prism run` again.",
                    if rs.status == RunStatus::Blocked {
                        "blocked"
                    } else {
                        "paused"
                    },
                    approvals.join(", ")
                );
                        record_event(workspace_root, rs, info_event(None, "info", message))?;
                    }
                    if !awaiting.is_empty() {
                        let message = format!(
                    "Run {}: waiting for a human on {}. Do the work in each ticket's worktree, run `prism ticket submit <ticket_id> --summary \"<what you did>\"`, then `prism run` again.",
                    if rs.status == RunStatus::Blocked {
                        "blocked"
                    } else {
                        "paused"
                    },
                    awaiting.join(", ")
                );
                        record_event(workspace_root, rs, info_event(None, "info", message))?;
                    }
                    rs.updated_at_epoch_secs = now_epoch_secs();
                    save_run_state(workspace_root, rs)?;
                    break;
                }

                // Work resumed: the next wait for a person starts its own clock.
                human_wait_since = None;
                last_human_wait_notice.clear();

                let domain_profile = {
                    let guard = lock_state(&state_lock);
                    guard.0.domain_profile.clone()
                };

                // Hand each picked ticket to its own worker thread (an isolated git worktree each).
                for (ticket, ticket_state) in batch {
                    pool.active.insert(ticket.id.clone());
                    let tx = done_tx.clone();
                    let (wt_mgr, cfg, m_lock, s_lock, dag_p, stop_ref) = (
                        &worktree_mgr,
                        &config,
                        &merge_lock,
                        &state_lock,
                        dag_path.as_path(),
                        &stop,
                    );
                    let dp = domain_profile.clone();
                    let ticket_id = ticket.id.clone();
                    scope.spawn(move || {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            execute_ticket_in_worktree(
                                workspace_root,
                                dag_p,
                                cfg,
                                wt_mgr,
                                registry,
                                command_runner,
                                m_lock,
                                s_lock,
                                ticket,
                                ticket_state,
                                &dp,
                                stop_ref,
                            )
                        }));
                        let _ = tx.send(PoolDone::Ticket(ticket_id, result));
                    });
                }
            }
            Ok(())
        })();
        if result.is_err() {
            // Wind the workers down instead of leaving them to run on after an error.
            inbox_pause.store(true, Ordering::SeqCst);
        }
        result
    });
    pool_result?;

    let final_state = state_lock.into_inner().unwrap_or_else(|e| e.into_inner()).0;
    Ok(final_state)
}

/// Subjects the autonomous planner may act on right now: blocked tickets whose escalation kind is
/// planner-resolvable, and failed milestones awaiting a re-plan. Subjects waiting for a human are
/// never included.
fn planner_subjects(rs: &RunState, dag: &TicketDag) -> Vec<PlanSubject> {
    let mut subjects = Vec::new();
    for ticket in &dag.tickets {
        if ticket.status != TicketStatus::Blocked || rs.needs_human.contains_key(&ticket.id) {
            continue;
        }
        let resolvable = rs
            .tickets
            .get(&ticket.id)
            .and_then(|ts| ts.escalation.as_ref())
            .is_some_and(|e| !e.resolved && PLANNER_RESOLVABLE_KINDS.contains(&e.kind.as_str()));
        if resolvable {
            subjects.push(PlanSubject::Ticket(ticket.id.clone()));
        }
    }
    for replan in &rs.pending_milestone_replans {
        if !rs
            .needs_human
            .contains_key(&milestone_subject(&replan.milestone_id))
        {
            subjects.push(PlanSubject::Milestone(replan.milestone_id.clone()));
        }
    }
    // Findings of the high-stakes reviewer that cross slices, until the planner acted on them.
    for (key, hold) in &rs.reviews {
        if !hold.handled && !rs.needs_human.contains_key(key) {
            subjects.push(PlanSubject::Review(hold.subject.clone()));
        }
    }
    // Release-acceptance issues that wait for the planner.
    if let Some(subject) = acceptance::planner_subject(rs) {
        subjects.push(subject);
    }
    // One subject per broken command, however many tickets wait for it.
    for record in rs.base_broken.values() {
        if !record.handled && !rs.needs_human.contains_key(&base_subject(&record.command)) {
            subjects.push(PlanSubject::Base(record.command.clone()));
        }
    }
    subjects
}

/// What the run waits on a person for: blocked tickets, tickets to work on or submit, tickets at
/// a gate, subjects the planner gave up on and failed milestones. Tickets held for a missing tool
/// are left out (an answer through the inbox does not install it).
pub(crate) fn people_wait_list(rs: &RunState, dag: &TicketDag) -> Vec<String> {
    let mut out: Vec<String> = dag
        .tickets
        .iter()
        .filter(|t| {
            matches!(
                t.status,
                TicketStatus::Blocked | TicketStatus::AwaitingHuman
            )
        })
        .filter(|t| {
            rs.tickets
                .get(&t.id)
                .is_none_or(|ts| ts.missing_prerequisites.is_empty())
        })
        .map(|t| t.id.clone())
        .collect();
    out.extend(people_wait_subjects(rs));
    out.sort();
    out.dedup();
    out
}

/// What waits for a person besides tickets that are blocked or awaiting a human: open requests,
/// an acceptance decision and milestones nobody re-planned.
pub(crate) fn people_wait_subjects(rs: &RunState) -> Vec<String> {
    let mut out: Vec<String> = rs.needs_human.keys().cloned().collect();
    out.extend(acceptance::waits_for_approval(rs));
    out.extend(
        rs.pending_milestone_replans
            .iter()
            .map(|r| crate::board::milestone_subject(&r.milestone_id)),
    );
    out.sort();
    out.dedup();
    out
}

fn planner_work_pending(rs: &RunState, dag: &TicketDag, max_replans: u32) -> bool {
    max_replans > 0 && !planner_subjects(rs, dag).is_empty()
}

fn planner_event(
    subject: &PlanSubject,
    event_type: &str,
    model: &str,
    message: String,
) -> RunEvent {
    let mut event = info_event(None, event_type, message);
    match subject {
        PlanSubject::Ticket(id) => event.ticket_id = Some(id.clone()),
        PlanSubject::Milestone(id) => event.milestone_id = Some(id.clone()),
        PlanSubject::Review(reviewed) => match reviewed.strip_prefix("milestone:") {
            Some(id) => event.milestone_id = Some(id.to_string()),
            None => event.ticket_id = Some(reviewed.clone()),
        },
        PlanSubject::Base(_) | PlanSubject::Acceptance(_) => {}
    }
    event.state = Some(PLANNER_ROLE.to_string());
    event.model = Some(model.to_string());
    event
}

/// After a screened escalation was persisted: record it on the board (a declared deviation with
/// the original text) or hand it straight to a person (an environment blocker: never the
/// planner, shown as "Needs you — environment: ...").
fn hand_screened_escalation_on(
    workspace_root: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket_id: &str,
    role_key: &str,
    kind: Option<&'static str>,
    environment_display: Option<&str>,
    reason: &str,
) -> Result<(), RunnerError> {
    match kind {
        Some(crate::screening::KIND_DECLARED_DEVIATION) => {
            post_board(
                workspace_root,
                BoardEntry::new(
                    ticket_id.to_string(),
                    BoardKind::Decision,
                    ORCHESTRATOR_ROLE,
                    reason.to_string(),
                )
                .meta("outcome", "declared_deviation")
                .meta("declared_by", role_key.to_string()),
            );
        }
        Some(crate::screening::KIND_ENVIRONMENT_BLOCKER) => {
            let display = environment_display.unwrap_or(reason).to_string();
            let mut guard = lock_state(state_lock);
            let rs = &mut guard.0;
            rs.needs_human
                .insert(ticket_id.to_string(), display.clone());
            post_board(
                workspace_root,
                BoardEntry::new(
                    ticket_id.to_string(),
                    BoardKind::Decision,
                    ORCHESTRATOR_ROLE,
                    format!("{display}\n\n{reason}"),
                )
                .meta("outcome", "needs_human")
                .meta("kind", crate::screening::KIND_ENVIRONMENT_BLOCKER)
                .meta("declared_by", role_key.to_string()),
            );
            let mut event = info_event(Some(ticket_id), "escalation", display);
            event.state = Some(role_key.to_string());
            record_event(workspace_root, rs, event)?;
            save_run_state(workspace_root, rs)?;
        }
        _ => {}
    }
    Ok(())
}

/// Leave `subject` for a human: the planner never touches it again until a human resolves it.
/// For a milestone subject (the milestone itself or its review), the line telling a person how
/// to answer from the command line; empty for every other subject.
fn milestone_answer_hint(workspace_root: &Path, subject: &PlanSubject) -> String {
    let id = match subject {
        PlanSubject::Milestone(id) => id.as_str(),
        PlanSubject::Review(s) => match s.strip_prefix("milestone:") {
            Some(id) => id,
            None => return String::new(),
        },
        _ => return String::new(),
    };
    format!(
        "\n{}",
        rec(
            workspace_root,
            "milestone_answer_hint",
            &[("milestone_id", id.to_string())]
        )
    )
}

fn mark_needs_human(
    workspace_root: &Path,
    rs: &mut RunState,
    subject: &PlanSubject,
    author_role: &str,
    reason: &str,
) -> Result<(), RunnerError> {
    let key = subject.key();
    rs.needs_human.insert(key.clone(), reason.to_string());
    match subject {
        PlanSubject::Ticket(id) => {
            if let Some(esc) = rs.tickets.get_mut(id).and_then(|ts| ts.escalation.as_mut()) {
                esc.reason = format!(
                    "Needs a human: {reason}\n\nOriginal escalation ({}): {}",
                    esc.kind, esc.reason
                );
            }
        }
        PlanSubject::Milestone(id) => {
            match rs
                .pending_milestone_replans
                .iter_mut()
                .find(|r| &r.milestone_id == id)
            {
                Some(replan) => {
                    replan.reason = format!(
                        "Needs a human: {reason}\n\nOriginal failure: {}",
                        replan.reason
                    )
                }
                None => rs.pending_milestone_replans.push(MilestoneReplan {
                    milestone_id: id.clone(),
                    reason: format!("Needs a human: {reason}"),
                }),
            }
        }
        PlanSubject::Base(_) | PlanSubject::Review(_) | PlanSubject::Acceptance(_) => {}
    }
    post_board(
        workspace_root,
        BoardEntry::new(
            key.clone(),
            BoardKind::Decision,
            author_role,
            rec(
                workspace_root,
                "left_for_human",
                &[("reason", reason.to_string())],
            ) + &milestone_answer_hint(workspace_root, subject),
        )
        .meta("outcome", "needs_human"),
    );
    let mut event = planner_event(
        subject,
        "escalation",
        "",
        format!("{key} needs a human: {reason}"),
    );
    event.model = None;
    record_event(workspace_root, rs, event)
}

/// The subject was resolved (a person answered) while its planner pass was in flight: the late
/// result is dropped and says so. Returns whether it was.
fn discard_if_resolved(
    workspace_root: &Path,
    rs: &mut RunState,
    dag: &TicketDag,
    subject: &PlanSubject,
    model: &str,
) -> Result<bool, RunnerError> {
    if planner_subjects(rs, dag).contains(subject) {
        return Ok(false);
    }
    let key = subject.key();
    rs.planner_feedback.remove(&key);
    rs.planner_rejected_plan.remove(&key);
    record_event(
        workspace_root,
        rs,
        planner_event(
            subject,
            "planner",
            model,
            format!("Planner result for {key} discarded: it was resolved while the planner was working."),
        ),
    )?;
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs)?;
    Ok(true)
}

/// Record a planner attempt that changed nothing: the error is fed back on the next attempt, and
/// after the last allowed attempt the subject is left for a human.
#[allow(clippy::too_many_arguments)]
fn reject_plan(
    workspace_root: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    subject: &PlanSubject,
    model: &str,
    attempt: u32,
    max_attempts: u32,
    error: &str,
) -> Result<(), RunnerError> {
    let key = subject.key();
    let error = truncate_output(error, 1500);
    let mut guard = lock_state(state_lock);
    let (ref mut rs, ref dag) = *guard;
    if discard_if_resolved(workspace_root, rs, dag, subject, model)? {
        return Ok(());
    }
    rs.planner_feedback.insert(key.clone(), error.clone());
    *rs.rejected_plans.entry(key.clone()).or_insert(0) += 1;
    post_board(
        workspace_root,
        BoardEntry::new(
            key.clone(),
            BoardKind::Decision,
            PLANNER_ROLE,
            rec(
                workspace_root,
                "plan_rejected",
                &[
                    ("attempt", attempt.to_string()),
                    ("max_attempts", max_attempts.to_string()),
                    ("error", error.to_string()),
                ],
            ),
        )
        .model(model)
        .meta("outcome", "rejected"),
    );
    record_event(
        workspace_root,
        rs,
        planner_event(
            subject,
            "planner",
            model,
            format!("Planner intervention {attempt}/{max_attempts} for {key} rejected, nothing applied: {error}"),
        ),
    )?;
    if attempt >= max_attempts {
        if subject.is_restricted(rs) {
            rs.human_hints.insert(
                key.clone(),
                HumanHint {
                    tried: vec![rec(
                        workspace_root,
                        "human_request_tried_planner_rejected",
                        &[("error", error.to_string())],
                    )],
                    ..HumanHint::default()
                },
            );
        }
        mark_needs_human(
            workspace_root,
            rs,
            subject,
            ORCHESTRATOR_ROLE,
            &rec(
                workspace_root,
                "needs_human_planner_exhausted",
                &[
                    ("max_attempts", max_attempts.to_string()),
                    ("error", error.to_string()),
                ],
            ),
        )?;
    }
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs).map(|_| ())
}

/// Commit everything in a ticket worktree on its branch (orchestrator-owned paths excluded).
/// Returns whether a commit was made.
fn commit_worktree_changes(
    wt_path: &Path,
    message: &str,
    scope: Option<&crate::scope::Scope>,
) -> Result<bool, RunnerError> {
    // A scoped ticket: whatever lies outside its `change` tier is put back first, so staging
    // never meets a stray file (a sparse folder refuses `git add` of one).
    if let Some(scope) = scope {
        crate::scope::revert_outside_change(wt_path, scope).map_err(|stderr| RunnerError::Git {
            command: "scope guard".into(),
            stderr,
        })?;
    }
    let status =
        crate::gitread::status_entries(wt_path, false).map_err(|stderr| RunnerError::Git {
            command: "git status --porcelain".into(),
            stderr,
        })?;
    let in_merge = crate::gitread::ref_exists(wt_path, "MERGE_HEAD");
    if status.is_empty() && !in_merge {
        return Ok(false);
    }
    run_git_in(wt_path, &["add", "--all"])?;
    // Unstage orchestrator-owned/generated paths cleanly even if already in .gitignore
    for excluded in [
        ".prism/skills",
        ".prism/state",
        ".prism/cache",
        ".prism/tmp",
        ".prism/tickets-dag.json",
    ] {
        let _ = run_git_in(wt_path, &["reset", "-q", "HEAD", "--", excluded]);
    }
    let staged = run_git_in(wt_path, &["diff", "--cached", "--name-only"])?;
    if staged.trim().is_empty() && !in_merge {
        return Ok(false);
    }
    run_git_in(wt_path, &["commit", "-m", message])?;
    Ok(true)
}

/// Git side of a split: carry the original ticket's work over to the inheriting replacement's
/// branch (uncommitted changes included), then remove the original worktree and branch.
fn apply_split_git(
    workspace_root: &Path,
    worktree_mgr: &WorktreeManager,
    original_ticket: &str,
    inherit_into: Option<&str>,
) -> Result<(), RunnerError> {
    let orig_branch = worktree_mgr.branch_for(original_ticket)?;
    let orig_path = worktree_mgr.worktree_path_for(original_ticket)?;
    if orig_path.is_dir() {
        // An unfinished merge is dropped; the replacement merges the integration branch again.
        if crate::gitread::ref_exists(&orig_path, "MERGE_HEAD")
            && run_git_in(&orig_path, &["merge", "--abort"]).is_err()
        {
            let _ = run_git_in(&orig_path, &["reset", "--merge"]);
        }
        let wt_nm = orig_path.join("node_modules");
        if let Ok(meta) = std::fs::symlink_metadata(&wt_nm) {
            if meta.file_type().is_symlink() {
                let _ = std::fs::remove_file(&wt_nm);
            }
        }
        if inherit_into.is_some() {
            let scope = TicketDag::load_from_file(workspace_root.join(".prism/tickets-dag.json"))
                .ok()
                .and_then(|dag| {
                    let scope_id = dag
                        .tickets
                        .iter()
                        .find(|t| t.id == original_ticket)
                        .and_then(|t| t.scope.clone());
                    load_scope(workspace_root, scope_id.as_deref())
                });
            commit_worktree_changes(
                &orig_path,
                &format!("wip({original_ticket}): work carried over by planner split"),
                scope.as_ref(),
            )?;
        }
    }
    let branch_exists = crate::gitread::branch_exists(workspace_root, &orig_branch);
    if let (Some(inherit), true) = (inherit_into, branch_exists) {
        let new_branch = worktree_mgr.branch_for(inherit)?;
        run_git_in(workspace_root, &["branch", "-f", &new_branch, &orig_branch])?;
    }
    if orig_path.exists() || branch_exists {
        worktree_mgr.clean(original_ticket)?;
    }
    Ok(())
}

/// Autonomous planner pass. Runs between scheduling waves while no worker is running: for every
/// planner-resolvable blocked ticket and every failed milestone, the planning model is asked for a
/// plan, which Rust validates and applies as a whole or not at all.
///
/// Each subject gets at most `[runner].max_replans_per_subject` interventions (0 disables the
/// pass); after that, or on `escalate_human`, it is left for a human with the reason.
#[allow(clippy::too_many_arguments)]
fn run_planner_pass(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    effective_models: &[String],
    worktree_mgr: &WorktreeManager,
    registry: &dyn HarnessRegistry,
    state_lock: &Mutex<(RunState, TicketDag)>,
    stop: &StopSignal<'_>,
) -> Result<(), RunnerError> {
    let max_attempts = config.runner_config().max_replans_per_subject;
    if max_attempts == 0 {
        return Ok(());
    }
    let subjects = {
        let guard = lock_state(state_lock);
        planner_subjects(&guard.0, &guard.1)
    };
    if subjects.is_empty() {
        return Ok(());
    }
    // The planner's own pair is out of usage with no usable fallback: its subjects wait (or, past
    // the longest allowed wait, are left for a human). No intervention is spent.
    {
        let mut guard = lock_state(state_lock);
        let (ref mut rs, _) = *guard;
        if let AgentChoice::Wait { waiting_on } = choose_for(config, rs, &planner_agent(config)) {
            let wait = find_usage_wait(config, rs, &waiting_on).cloned();
            if let Some(wait) = wait.filter(|w| w.gave_up) {
                let reason = usage_give_up_reason(
                    workspace_root,
                    &wait,
                    config.runner_config().max_usage_wait_secs,
                );
                for subject in &subjects {
                    mark_needs_human(workspace_root, rs, subject, ORCHESTRATOR_ROLE, &reason)?;
                }
                rs.updated_at_epoch_secs = now_epoch_secs();
                save_run_state(workspace_root, rs)?;
            }
            return Ok(());
        }
    }
    let configured_attempts = max_attempts;
    for subject in subjects {
        if stop.requested() {
            break;
        }
        let key = subject.key();
        let (attempt, max_attempts) = {
            let mut guard = lock_state(state_lock);
            let (ref mut rs, ref dag) = *guard;
            // An earlier plan in this pass may already have dealt with this subject.
            if !planner_subjects(rs, dag).contains(&subject) {
                continue;
            }
            // An environment problem or a decision gets ONE pass, never the full allowance. It is
            // counted on its own: `replan_attempts` may already hold what a ticket created by a
            // planner split started with, which must not eat the one pass.
            if let PlanSubject::Review(_) = &subject {
                let max_rounds = config.runner_config().max_review_rounds_per_milestone;
                let rounds = rs.review_rounds.get(&key).cloned().unwrap_or_default();
                if max_rounds > 0 && rounds.len() as u32 > max_rounds {
                    let latest = rs
                        .reviews
                        .get(&key)
                        .map(|h| h.findings.clone())
                        .unwrap_or_default();
                    mark_needs_human(
                        workspace_root,
                        rs,
                        &subject,
                        ORCHESTRATOR_ROLE,
                        &rec(
                            workspace_root,
                            "needs_human_review_rounds",
                            &[
                                ("max_rounds", max_rounds.to_string()),
                                ("rounds", (rounds.len() as u32 - 1).to_string()),
                                (
                                    "summary",
                                    review::rounds_summary(&rounds[..rounds.len() - 1]),
                                ),
                                ("findings", latest),
                            ],
                        ),
                    )?;
                    rs.updated_at_epoch_secs = now_epoch_secs();
                    save_run_state(workspace_root, rs)?;
                    continue;
                }
            }
            let restricted = subject.is_restricted(rs);
            let max_attempts = configured_attempts;
            let used = rs.replan_attempts.get(&key).copied().unwrap_or(0);
            let (exhausted, shown_max) = if restricted {
                (rs.restricted_passes.get(&key).copied().unwrap_or(0) >= 1, 1)
            } else {
                (used >= max_attempts, max_attempts)
            };
            if exhausted {
                mark_needs_human(
                    workspace_root,
                    rs,
                    &subject,
                    ORCHESTRATOR_ROLE,
                    &rec(
                        workspace_root,
                        "needs_human_blocked_again",
                        &[("max_attempts", shown_max.to_string())],
                    ),
                )?;
                rs.updated_at_epoch_secs = now_epoch_secs();
                save_run_state(workspace_root, rs)?;
                continue;
            }
            // The whole lineage of a split ticket is bounded too.
            let root = lineage_root_of(rs, &key);
            let lineage_used = rs.lineage_interventions.get(&root).copied().unwrap_or(0);
            let lineage_max = if root.starts_with("acceptance:") {
                config.runner_config().max_replans_per_acceptance_round
            } else {
                config.runner_config().max_replans_per_lineage
            };
            if !restricted && lineage_max > 0 && lineage_used >= lineage_max {
                mark_needs_human(
                    workspace_root,
                    rs,
                    &subject,
                    ORCHESTRATOR_ROLE,
                    &rec(
                        workspace_root,
                        "needs_human_lineage_exhausted",
                        &[
                            ("max_attempts", lineage_max.to_string()),
                            ("root", root.clone()),
                        ],
                    ),
                )?;
                rs.updated_at_epoch_secs = now_epoch_secs();
                save_run_state(workspace_root, rs)?;
                continue;
            }
            // Counted before the dispatch, so a crash mid-intervention cannot loop forever.
            rs.lineage_interventions.insert(root, lineage_used + 1);
            if restricted {
                *rs.restricted_passes.entry(key.clone()).or_insert(0) += 1;
            }
            rs.replan_attempts.insert(key.clone(), used + 1);
            save_run_state(workspace_root, rs)?;
            (
                if restricted { 1 } else { used + 1 },
                if restricted { 1 } else { max_attempts },
            )
        };
        plan_one_subject(
            workspace_root,
            dag_path,
            config,
            effective_models,
            worktree_mgr,
            registry,
            state_lock,
            stop,
            &subject,
            attempt,
            max_attempts,
        )?;
    }
    Ok(())
}

/// One planner intervention for `subject`: dispatch the planning model in a throwaway checkout of
/// the integration HEAD, parse its plan, and apply it atomically.
#[allow(clippy::too_many_arguments)]
fn plan_one_subject(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    effective_models: &[String],
    worktree_mgr: &WorktreeManager,
    registry: &dyn HarnessRegistry,
    state_lock: &Mutex<(RunState, TicketDag)>,
    stop: &StopSignal<'_>,
    subject: &PlanSubject,
    attempt: u32,
    max_attempts: u32,
) -> Result<(), RunnerError> {
    let key = subject.key();
    let runner_cfg = config.runner_config();
    // Role `planner`: its own pair, or its fallback while that pair is out of usage.
    let give_back_attempt = |state_lock: &Mutex<(RunState, TicketDag)>| -> Result<(), RunnerError> {
        let mut guard = lock_state(state_lock);
        if let Some(used) = guard.0.replan_attempts.get_mut(&key) {
            *used = used.saturating_sub(1);
        }
        if let Some(used) = guard.0.restricted_passes.get_mut(&key) {
            *used = used.saturating_sub(1);
        }
        let root = lineage_root_of(&guard.0, &key);
        if let Some(used) = guard.0.lineage_interventions.get_mut(&root) {
            *used = used.saturating_sub(1);
        }
        save_run_state(workspace_root, &guard.0).map(|_| ())
    };
    let choice = {
        let guard = lock_state(state_lock);
        choose_for(config, &guard.0, &planner_agent(config))
    };
    let (pair, on_fallback) = match choice {
        AgentChoice::Run { pair, fallback } => (pair, fallback),
        AgentChoice::Wait { .. } => return give_back_attempt(state_lock),
    };
    let agent_use = AgentUse::new(&pair, on_fallback);
    crate::prompts::begin_read_log();
    let model = pair.model.clone();
    let adapter = match registry.adapter(&pair.harness) {
        Ok(adapter) => adapter,
        Err(err) => {
            return reject_plan(
                workspace_root,
                state_lock,
                subject,
                &model,
                attempt,
                max_attempts,
                &rec(
                    workspace_root,
                    "planner_harness_not_started",
                    &[
                        ("harness", pair.harness.to_string()),
                        ("err", err.to_string()),
                    ],
                ),
            );
        }
    };
    // Snapshot what the prompt needs.
    let (
        dag_snapshot,
        domain_profile,
        subject_title,
        kind,
        reason,
        description,
        current_state,
        gate_output,
        previous_error,
        parents,
    ) = {
        let guard = lock_state(state_lock);
        let (ref rs, ref dag) = *guard;
        let previous_error = rs.planner_feedback.get(&key).cloned();
        match subject {
            PlanSubject::Ticket(id) => {
                let ticket = dag.tickets.iter().find(|t| &t.id == id);
                let ts = rs.tickets.get(id);
                let esc = ts.and_then(|ts| ts.escalation.as_ref());
                let gate_output = ts
                    .map(|ts| {
                        ts.last_command_logs
                            .iter()
                            .filter(|log| !log.success)
                            .map(|log| {
                                rec(
                                    workspace_root,
                                    "gate_output_entry",
                                    &[
                                        ("command", log.command.to_string()),
                                        ("exit_code", log_exit_text(workspace_root, log)),
                                        (
                                            "output",
                                            command_output_note(workspace_root, log).to_string(),
                                        ),
                                    ],
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let parents: Vec<(String, String)> = ticket
                    .map(|t| {
                        t.depends_on
                            .iter()
                            .map(|d| (d.clone(), ticket_title(dag, d)))
                            .collect()
                    })
                    .unwrap_or_default();
                (
                    dag.clone(),
                    rs.domain_profile.clone(),
                    ticket.map(|t| t.title.clone()).unwrap_or_default(),
                    esc.map(|e| e.kind.clone())
                        .unwrap_or_else(|| "blocked".into()),
                    esc.map(|e| e.reason.clone()).unwrap_or_default(),
                    ticket.map(|t| t.description.clone()),
                    ts.map(|ts| ts.state_machine.current_state().id.clone()),
                    gate_output,
                    previous_error,
                    parents,
                )
            }
            PlanSubject::Base(command) => {
                let record = rs.base_broken.get(command);
                let tickets = record.map(|b| b.tickets.clone()).unwrap_or_default();
                let reason = render_note(
                    workspace_root,
                    "reasons/base-broken",
                    &PromptData::new()
                        .set("command", command.clone())
                        .set(
                            "head",
                            record
                                .map(|b| b.head_sha.chars().take(12).collect::<String>())
                                .unwrap_or_default(),
                        )
                        .set("tickets", tickets.join(", "))
                        .set(
                            "base_output",
                            record.map(|b| b.base_output.clone()).unwrap_or_default(),
                        )
                        .set(
                            "ticket_output",
                            record.map(|b| b.ticket_output.clone()).unwrap_or_default(),
                        ),
                );
                let parents: Vec<(String, String)> = tickets
                    .iter()
                    .map(|d| (d.clone(), ticket_title(dag, d)))
                    .collect();
                (
                    dag.clone(),
                    rs.domain_profile.clone(),
                    command.clone(),
                    "base_broken".to_string(),
                    reason,
                    None,
                    None,
                    String::new(),
                    previous_error,
                    parents,
                )
            }
            PlanSubject::Review(reviewed) => {
                let hold = rs.reviews.get(&key);
                let findings = hold.map(|h| h.findings.clone()).unwrap_or_default();
                let ticket = dag.tickets.iter().find(|t| &t.id == reviewed);
                let milestone = reviewed
                    .strip_prefix("milestone:")
                    .and_then(|id| dag.milestones.iter().find(|m| m.id == id));
                let parents: Vec<(String, String)> = match (ticket, milestone) {
                    (Some(t), _) => t
                        .depends_on
                        .iter()
                        .map(|d| (d.clone(), ticket_title(dag, d)))
                        .collect(),
                    (_, Some(m)) => m
                        .required_tickets
                        .iter()
                        .map(|d| (d.clone(), ticket_title(dag, d)))
                        .collect(),
                    _ => Vec::new(),
                };
                (
                    dag.clone(),
                    rs.domain_profile.clone(),
                    match (ticket, milestone) {
                        (Some(t), _) => t.title.clone(),
                        (_, Some(m)) => format!("{} ({})", m.label, m.version),
                        _ => reviewed.clone(),
                    },
                    "review_findings".to_string(),
                    findings,
                    ticket.map(|t| t.description.clone()),
                    rs.tickets
                        .get(reviewed)
                        .map(|ts| ts.state_machine.current_state().id.clone()),
                    String::new(),
                    previous_error,
                    parents,
                )
            }
            PlanSubject::Acceptance(_) => {
                let (title, reason) = acceptance::subject_reason(workspace_root, rs);
                (
                    dag.clone(),
                    rs.domain_profile.clone(),
                    title,
                    "acceptance_issues".to_string(),
                    reason,
                    None,
                    None,
                    String::new(),
                    previous_error,
                    Vec::new(),
                )
            }
            PlanSubject::Milestone(id) => {
                let milestone = dag.milestones.iter().find(|m| &m.id == id);
                let reason = rs
                    .pending_milestone_replans
                    .iter()
                    .find(|r| &r.milestone_id == id)
                    .map(|r| r.reason.clone())
                    .unwrap_or_default();
                let parents: Vec<(String, String)> = milestone
                    .map(|m| {
                        m.required_tickets
                            .iter()
                            .map(|d| (d.clone(), ticket_title(dag, d)))
                            .collect()
                    })
                    .unwrap_or_default();
                (
                    dag.clone(),
                    rs.domain_profile.clone(),
                    milestone
                        .map(|m| format!("{} ({})", m.label, m.version))
                        .unwrap_or_default(),
                    "milestone_e2e_failed".to_string(),
                    reason,
                    None,
                    None,
                    String::new(),
                    previous_error,
                    parents,
                )
            }
        }
    };
    let board = read_board(workspace_root).unwrap_or_default();
    let labels = crate::prompts::labels(workspace_root);
    let thread = render_prompt_sections_with(
        &board,
        &ThreadContext {
            subject: key.clone(),
            thread_heading: labels.get("thread_planner").cloned().unwrap_or_default(),
            parents,
            in_progress: Vec::new(),
        },
        runner_cfg.thread_budget_chars,
        &labels,
    );
    let rejected_plan = lock_state(state_lock)
        .0
        .planner_rejected_plan
        .get(&key)
        .cloned();
    let design = crate::design::context(
        &config.design_config(),
        &dag_snapshot.conventions.ui_guide,
        dag_snapshot.resolved_domain_profile(),
        workspace_root,
        workspace_root,
    );
    let prompt = build_planner_prompt(&PlannerPromptInput {
        workspace_root,
        subject,
        subject_title,
        kind,
        reason,
        description,
        current_state,
        gate_output,
        thread,
        dag: &dag_snapshot,
        state_ids: config
            .state_machines
            .implementation
            .states
            .iter()
            .filter(|s| !s.is_milestone_scope())
            .map(|s| s.id.clone())
            .collect(),
        attempt,
        max_attempts,
        previous_error,
        rejected_plan,
        signature: match subject {
            PlanSubject::Base(command) => lock_state(state_lock)
                .0
                .base_broken
                .get(command)
                .and_then(|b| b.signature.clone()),
            _ => None,
        },
        design,
    });

    let prepared = crate::gitread::head_sha(workspace_root, false)
        .map_err(|stderr| RunnerError::Git {
            command: "git rev-parse HEAD".into(),
            stderr,
        })
        .and_then(|sha| {
            prepare_detached_checkout(
                workspace_root,
                worktree_mgr,
                dag_path,
                "planner",
                &key,
                &sha,
            )
        });
    let checkout = match prepared {
        Ok(checkout) => checkout,
        Err(err) => {
            return reject_plan(
                workspace_root,
                state_lock,
                subject,
                &model,
                attempt,
                max_attempts,
                &rec(
                    workspace_root,
                    "planner_checkout_failed",
                    &[("err", err.to_string())],
                ),
            );
        }
    };
    let _checkout_guard = MilestoneCheckoutGuard {
        workspace_root,
        checkout: checkout.clone(),
    };
    // Warns when the planner's scratch grew too large; the folder itself is finished once the
    // subject is resolved (the plan applied).
    let mut scratch_guard = ScratchGuard::new(
        workspace_root,
        config,
        format!("planner-{key}"),
        key.clone(),
        false,
    );

    let mut env = vec![
        ("PRISM_PLANNER_SUBJECT".to_string(), key.clone()),
        (
            "PRISM_SCRATCH".to_string(),
            scratch_dir_for(workspace_root, &format!("planner-{key}")),
        ),
        ("PRISM_STATE_ID".to_string(), PLANNER_ROLE.to_string()),
        ("PRISM_DOMAIN_PROFILE".to_string(), domain_profile),
        ("PRISM_MODEL".to_string(), model.clone()),
        ("PRISM_VISUAL_TIER".to_string(), "none".to_string()),
        (
            "PRISM_EXECUTION_PHASE".to_string(),
            PLANNER_ROLE.to_string(),
        ),
        (
            "PRISM_WORKSPACE_ROOT".to_string(),
            workspace_root.display().to_string(),
        ),
    ];
    if let PlanSubject::Milestone(id) = subject {
        env.push(("PRISM_PLANNER_MILESTONE_ID".to_string(), id.clone()));
    }
    if let PlanSubject::Review(reviewed) = subject {
        if let Some(id) = reviewed.strip_prefix("milestone:") {
            env.push(("PRISM_PLANNER_MILESTONE_ID".to_string(), id.to_string()));
        }
    }
    let invocation = HarnessInvocation {
        working_dir: checkout.clone(),
        prompt,
        model: Some(model.clone()),
        skill_file: None,
        env,
        resume_session: None,
    };
    {
        let mut guard = lock_state(state_lock);
        guard.0.updated_at_epoch_secs = now_epoch_secs();
        record_event(
            workspace_root,
            &mut guard.0,
            planner_event(
                subject,
                "planner",
                &model,
                format!(
                    "Dispatching planner intervention {attempt}/{max_attempts} for {key} to {model}"
                ),
            ),
        )?;
        save_run_state(workspace_root, &guard.0)?;
    }

    // Provider outages are retried with the configured back-off before the attempt is spent.
    let mut backoff_attempts = 0usize;
    let mut limit_captured = false;
    let planner_step = ActiveStepGuard::begin(
        workspace_root,
        state_lock,
        ActiveStep::agent(
            &format!("planner:{key}"),
            PLANNER_ROLE,
            &format!("{} / {}", pair.harness, model),
            now_epoch_secs(),
        ),
    );
    let invoked = loop {
        match adapter.invoke(&invocation) {
            Ok(out) => break Ok(out),
            Err(err) => {
                if !limit_captured && !shutdown_requested() {
                    if let Some(limit) =
                        usage_limit_from_error(workspace_root, &err, now_epoch_secs())
                    {
                        limit_captured = true;
                        if let Some(probe) = capture_usage_limit(
                            workspace_root,
                            config,
                            registry,
                            &pair,
                            Some(PLANNER_ROLE),
                            Some(&key),
                            &err,
                            &limit,
                        )
                        .cross_check
                        {
                            account_probe(state_lock, &probe);
                        }
                    }
                }
                match runner_cfg.backoff_secs.get(backoff_attempts).copied() {
                    Some(delay_secs)
                        if !stop.requested()
                            && harness_error_is_provider_unavailable(workspace_root, &err) =>
                    {
                        backoff_attempts += 1;
                        sleep_unless_stopped(Duration::from_secs(delay_secs), stop);
                    }
                    _ => break Err(err),
                }
            }
        }
    };
    drop(planner_step);
    let output = match invoked {
        Ok(out) => out,
        Err(err) => {
            if shutdown_requested() || stop.requested() {
                // PRISM stopped the planner itself: the intervention was not used.
                return give_back_attempt(state_lock);
            }
            // Out of usage: the pair is marked exhausted and the intervention is not spent. The
            // next pass uses the planner's fallback, or waits.
            if let Some(limit) = usage_limit_from_error(workspace_root, &err, now_epoch_secs()) {
                {
                    let mut guard = lock_state(state_lock);
                    let wait = mark_pair_exhausted(&mut guard.0, config, &pair, &limit);
                    let mut event = planner_event(
                        subject,
                        "usage_wait",
                        &model,
                        format!(
                            "The planner's pair {} is out of usage ({}); waiting {}.",
                            pair.label(),
                            truncate_output(&limit.reason, 300),
                            usage_wait_until(
                                workspace_root,
                                wait.resume_at_epoch_secs,
                                wait.next_probe_at_epoch_secs
                            )
                        ),
                    );
                    event.agent = Some(agent_use.clone());
                    record_event(workspace_root, &mut guard.0, event)?;
                }
                return give_back_attempt(state_lock);
            }
            if let HarnessError::BudgetExceeded {
                usage: Some(usage), ..
            } = &err
            {
                let mut guard = lock_state(state_lock);
                accumulate_priced_usage(
                    workspace_root,
                    config,
                    &mut guard.0,
                    &agent_use,
                    PLANNER_ROLE,
                    usage,
                );
            }
            return reject_plan(
                workspace_root,
                state_lock,
                subject,
                &model,
                attempt,
                max_attempts,
                &rec(
                    workspace_root,
                    "planner_dispatch_failed",
                    &[("err", err.to_string())],
                ),
            );
        }
    };

    // Token accounting under role `planner`.
    {
        let usage = dispatch_usage(&output, &invocation.prompt);
        let mut guard = lock_state(state_lock);
        let rs = &mut guard.0;
        accumulate_priced_usage(workspace_root, config, rs, &agent_use, PLANNER_ROLE, &usage);
        let mut event = planner_event(
            subject,
            "usage",
            &model,
            usage_message(&format!("Planner for {key}"), PLANNER_ROLE, &model, &usage),
        );
        event.tokens = Some(usage.total_tokens() as usize);
        event.estimated = usage.estimated;
        event.usage = Some(usage);
        event.agent = Some(agent_use.clone());
        event.config = Some(dispatch_config(
            workspace_root,
            config,
            rs,
            &pair.harness,
            &model,
        )?);
        record_event(workspace_root, rs, event)?;
        save_run_state(workspace_root, rs)?;
    }

    // Rejections and effects are worded by the workspace's `planner/messages.md`.
    let parsed = crate::prompts::with_root(workspace_root, || parse_planner_plan(&output.stdout));
    let plan = match parsed {
        Ok(plan) => plan,
        Err(parse_error) => match &output.signal {
            // No plan, but an explicit request for a human: honour it.
            AgentSignal::Blocked { reason, .. }
            | AgentSignal::EscalateToPlanning { reason, .. } => crate::planner::PlannerPlan {
                rationale: String::new(),
                actions: vec![crate::planner::PlanAction::EscalateHuman {
                    reason: reason.clone(),
                    options: Vec::new(),
                    recommended: None,
                }],
            },
            _ => {
                return reject_plan(
                    workspace_root,
                    state_lock,
                    subject,
                    &model,
                    attempt,
                    max_attempts,
                    &parse_error,
                );
            }
        },
    };

    // Apply to copies; commit only a plan that is valid as a whole.
    let mut guard = lock_state(state_lock);
    {
        let (ref mut rs, ref dag) = *guard;
        if discard_if_resolved(workspace_root, rs, dag, subject, &model)? {
            scratch_guard.finish = true;
            return Ok(());
        }
    }
    let mut next_rs = guard.0.clone();
    let mut next_dag = guard.1.clone();
    let applied: Result<PlanOutcome, String> = crate::prompts::with_root(workspace_root, || {
        apply_plan(
            &mut next_rs,
            &mut next_dag,
            config,
            effective_models,
            subject,
            &plan,
        )
    })
    .and_then(|outcome| {
        for split in &outcome.splits {
            apply_split_git(
                workspace_root,
                worktree_mgr,
                &split.original_ticket,
                split.inherit_into.as_deref(),
            )
            .map_err(|e| {
                rec(
                    workspace_root,
                    "planner_split_git_failed",
                    &[
                        ("ticket_id", split.original_ticket.to_string()),
                        ("e", e.to_string()),
                    ],
                )
            })?;
        }
        // The setup commands must run a committed script and change nothing on the machine.
        if !outcome.setup_commands_added.is_empty() {
            let (_, rejected) = crate::provisioning::partition(
                &outcome.setup_commands_added,
                &checkout,
                workspace_root,
            );
            if !rejected.is_empty() {
                let rows = rejected
                    .iter()
                    .map(|r| {
                        format!(
                            "`{}`: {}",
                            r.command,
                            crate::prompts::phrase(
                                workspace_root,
                                "reasons/setup-command-rejected",
                                r.reason,
                                &[],
                            )
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                return Err(rows);
            }
        }
        Ok(outcome)
    });
    let outcome = match applied {
        Ok(outcome) => outcome,
        Err(error) => {
            // Kept so the retry changes only what was rejected.
            if let Ok(json) = serde_json::to_string_pretty(&plan) {
                guard.0.planner_rejected_plan.insert(key.clone(), json);
            }
            drop(guard);
            return reject_plan(
                workspace_root,
                state_lock,
                subject,
                &model,
                attempt,
                max_attempts,
                &error,
            );
        }
    };
    // Workers run beside the planner: a plan may not change a ticket that is being worked on.
    let touched_in_flight = guard.0.in_flight.iter().find(|id| {
        let before = guard.1.tickets.iter().find(|t| &t.id == *id);
        let after = next_dag.tickets.iter().find(|t| &t.id == *id);
        before != after
    });
    if let Some(id) = touched_in_flight {
        let error = format!(
            "ticket {id} is being worked on right now; leave it alone (change only blocked tickets and new tickets)"
        );
        drop(guard);
        return reject_plan(
            workspace_root,
            state_lock,
            subject,
            &model,
            attempt,
            max_attempts,
            &error,
        );
    }
    let new_ticket_ids: Vec<String> = next_dag
        .tickets
        .iter()
        .filter(|t| !guard.1.tickets.iter().any(|old| old.id == t.id))
        .map(|t| t.id.clone())
        .collect();
    *guard = (next_rs, next_dag);
    let (ref mut rs, ref mut dag) = *guard;
    // The subject is resolved: its planner scratch goes, and so does that of every ticket the
    // plan superseded (their worktrees were removed with the split).
    scratch_guard.finish = true;
    for ts in rs
        .tickets
        .iter()
        .filter(|(_, ts)| ts.status == TicketStatus::Superseded)
    {
        finish_scratch(workspace_root, config, ts.0);
    }
    rs.planner_feedback.remove(&key);
    rs.planner_rejected_plan.remove(&key);
    if !outcome.setup_commands_added.is_empty() {
        // Worktrees prepared before this moment lack the setup; same lock hold as the plan swap.
        rs.setup_generation += 1;
    }
    if let PlanSubject::Base(command) = subject {
        if let Some(record) = rs.base_broken.get_mut(command) {
            record.handled = true;
            record.fix_tickets = new_ticket_ids.clone();
            if !outcome.setup_commands_added.is_empty() {
                // Checked again on the next tick, with the new setup commands.
                record.setup_fix_applied = true;
                record.head_sha.clear();
            }
        }
    }
    if let Some(reason) = outcome.escalate_human.as_deref() {
        let tried = vec![rec(
            workspace_root,
            "human_request_tried_planner_said",
            &[("reason", reason.to_string())],
        )];
        rs.human_hints.insert(
            key.clone(),
            HumanHint {
                options: outcome
                    .escalate_options
                    .iter()
                    .map(|o| HumanOption {
                        label: o.label.trim().to_string(),
                        detail: o.detail.trim().to_string(),
                    })
                    .collect(),
                recommended: outcome.escalate_recommended.unwrap_or(1),
                explicit: outcome.escalate_recommended.is_some_and(|n| n >= 1),
                tried,
                command: String::new(),
                skipped: String::new(),
                ..HumanHint::default()
            },
        );
    }
    if matches!(subject, PlanSubject::Review(_)) && outcome.escalate_human.is_none() {
        review::mark_handled(rs, &key, new_ticket_ids.clone());
    }
    if matches!(subject, PlanSubject::Acceptance(_)) && outcome.escalate_human.is_none() {
        acceptance::mark_planned(rs, new_ticket_ids.clone());
        let message = rec_acceptance(
            workspace_root,
            "planned_by_planner",
            &[
                (
                    "round",
                    rs.acceptance.as_ref().map_or(0, |a| a.round).to_string(),
                ),
                ("tickets", new_ticket_ids.join(", ")),
            ],
        );
        record_event(workspace_root, rs, info_event(None, "acceptance", message))?;
    }
    for effect in &outcome.effects {
        let mut entry = BoardEntry::new(
            effect.subject.clone(),
            effect.kind,
            PLANNER_ROLE,
            effect.body.clone(),
        )
        .model(model.clone())
        .meta("planner_subject", key.clone());
        for (k, v) in &effect.metadata {
            entry.metadata.insert(k.clone(), v.clone());
        }
        post_board(workspace_root, entry);
        let mut event = planner_event(subject, "planner", &model, effect.body.clone());
        if !effect.subject.starts_with("milestone:") {
            event.ticket_id = Some(effect.subject.clone());
        }
        record_event(workspace_root, rs, event)?;
    }
    if let Some(reason) = outcome.escalate_human.as_deref() {
        // A milestone or review subject (a ticket whose description contradicts its criteria, for
        // example) the planner took to a person WITH a recommended option is decided by PRISM
        // under `auto_decide = "recommended"`: once, and the planner gets the pass again with
        // the choice written into its findings.
        let options: Vec<HumanOption> = outcome
            .escalate_options
            .iter()
            .map(|o| HumanOption {
                label: o.label.trim().to_string(),
                detail: o.detail.trim().to_string(),
            })
            .collect();
        let recommended = outcome.escalate_recommended.unwrap_or(0);
        let decide_here = matches!(subject, PlanSubject::Milestone(_) | PlanSubject::Review(_))
            && config.runner_config().auto_decide == crate::config::AutoDecide::Recommended
            && (1..=options.len()).contains(&recommended)
            && !rs.auto_decisions.iter().any(|d| d.ticket_id == key);
        if decide_here {
            decide::apply_recommended_for_subject(
                workspace_root,
                &config.planning.spec_path,
                rs,
                &key,
                reason,
                (&options, recommended),
            )?;
        } else {
            mark_needs_human(workspace_root, rs, subject, PLANNER_ROLE, reason)?;
        }
    }
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs)?;
    dag.save_to_file(dag_path)?;
    Ok(())
}

/// The wording of a record of the release-acceptance stage (`acceptance/messages.md`).
fn rec_acceptance(workspace_root: &Path, key: &str, pairs: &[(&str, String)]) -> String {
    crate::prompts::phrase(workspace_root, "acceptance/messages", key, pairs)
}

fn ticket_title(dag: &TicketDag, ticket_id: &str) -> String {
    dag.tickets
        .iter()
        .find(|t| t.id == ticket_id)
        .map(|t| t.title.clone())
        .unwrap_or_default()
}

/// Resolve a role alias (`planning`, `fast`, `e2e_vision`, ...) or a raw model ID to a concrete model.
/// `planning` falls back to `[planning].default_model` when no alias is configured.
pub fn resolve_role_model(config: &PrismConfig, alias_or_model: &str) -> String {
    let resolved = config.resolve_model_alias(alias_or_model);
    if alias_or_model == "planning" && (resolved == "planning" || resolved.trim().is_empty()) {
        config.resolve_model_alias(&config.planning.default_model)
    } else {
        resolved
    }
}

fn is_paused(flag: Option<&Arc<AtomicBool>>) -> bool {
    flag.map(|f| f.load(Ordering::SeqCst)).unwrap_or(false)
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

/// Whether a step that ended `blocked` or escalated did so because of the commands its agent was
/// refused: its stated reason names one of them (the whole command or its program and
/// subcommand), or it states no reason and no kind at all. Any other reason (a contradiction in
/// the criteria, a failing gate, an environment fault) keeps its own route.
/// The refused commands of one step as one terse list for the single board note: each command cut
/// to a line, at most [`DENIAL_NOTE_MAX`] of them, the rest counted.
fn denial_list(denials: &[String]) -> String {
    const DENIAL_NOTE_MAX: usize = 5;
    const DENIAL_NOTE_CHARS: usize = 160;
    let mut parts: Vec<String> = denials
        .iter()
        .take(DENIAL_NOTE_MAX)
        .map(|d| {
            let one_line = d.split_whitespace().collect::<Vec<_>>().join(" ");
            if one_line.chars().count() > DENIAL_NOTE_CHARS {
                let cut: String = one_line.chars().take(DENIAL_NOTE_CHARS).collect();
                format!("{cut}...")
            } else {
                one_line
            }
        })
        .collect();
    if denials.len() > DENIAL_NOTE_MAX {
        parts.push(format!("and {} more", denials.len() - DENIAL_NOTE_MAX));
    }
    parts.join("`, `")
}

fn refusal_explains_stop(signal: &AgentSignal, denials: &[String]) -> bool {
    let (reason, kind) = match signal {
        AgentSignal::Blocked { reason, kind, .. } => (reason.as_str(), kind.as_deref()),
        AgentSignal::EscalateToPlanning { reason, .. } => (reason.as_str(), None),
        _ => return false,
    };
    if reason.trim().is_empty() {
        return kind.is_none_or(|k| k.trim().is_empty());
    }
    let reason = reason.to_ascii_lowercase();
    denials.iter().any(|command| {
        let command = command.to_ascii_lowercase();
        reason.contains(command.trim())
            || crate::permissions::command_prefixes(&command)
                .iter()
                .any(|prefix| {
                    // A program and subcommand (`cargo test`) or a path (`./target/debug/app`);
                    // a bare word (`git`, `make`) is too common in prose to count.
                    (prefix.contains(' ') || prefix.contains('/'))
                        && reason.contains(prefix.as_str())
                })
    })
}

/// What a permission card offers for the commands an agent was refused: a compound refusal is
/// offered as its individually allowlistable parts, never as the whole string; parts that cannot
/// be allowed safely are named with a one-line reason. Returns `(commands listed, skipped note)`.
fn permission_listing(denied: &[String]) -> (Vec<String>, String) {
    let parts = crate::permissions::refusal_parts(denied);
    let skipped = parts.skipped_note();
    let mut listed: Vec<String> = Vec::new();
    for entry in denied {
        let own = crate::permissions::refusal_parts(std::slice::from_ref(entry));
        let simple = own.skipped.is_empty()
            && own.allowable.len() == 1
            && !entry.contains([';', '&', '|', '\n']);
        let shown: Vec<String> = if simple {
            vec![entry.clone()]
        } else {
            own.allowable
        };
        for item in shown {
            if !listed.contains(&item) {
                listed.push(item);
            }
        }
    }
    if listed.is_empty() {
        listed = denied.to_vec();
    }
    (listed, skipped)
}

/// Stop a ticket on ONE card that lists every command its agent was refused (the person allows
/// them with one click, switches to allow-everything, or changes the ticket). Not an environment
/// problem and nothing for the planner.
#[allow(clippy::too_many_arguments)]
fn raise_permission_card(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket: &Ticket,
    state_id: &str,
    state_model: &str,
    role_key: &str,
    wt_path: &Path,
    ts: &mut TicketRunState,
    denied: &[String],
) -> Result<(), RunnerError> {
    let (listed, skipped) = permission_listing(denied);
    let command = listed.join(" ; ");
    let first = listed.first().cloned().unwrap_or_default();
    let others: Vec<String> = listed.iter().skip(1).cloned().collect();
    let reason = render_note(
        workspace_root,
        "reasons/permission-denied",
        &PromptData::new()
            .set("state.id", state_id.to_string())
            .set("command", first)
            .set("others", others.join("`, `"))
            .set("skipped", skipped.clone()),
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket.id.clone(),
            BoardKind::Attempt,
            role_key,
            rec(
                workspace_root,
                "attempt_permission_denied",
                &[("command", denied.join("`, `"))],
            ),
        )
        .model(state_model.to_string())
        .state(state_id.to_string())
        .meta("signal", "permission_denied")
        .meta(
            "changed_files",
            changed_files_in_worktree(wt_path, workspace_root),
        ),
    );
    ts.status = TicketStatus::Blocked;
    ts.escalation = Some(EscalationRecord {
        ticket_id: ticket.id.clone(),
        kind: human::KIND_PERMISSION_DENIED.into(),
        target_planning_state: None,
        reason: reason.clone(),
        resolved: false,
        resolution_note: None,
    });
    {
        let mut guard = lock_state(state_lock);
        guard.0.needs_human.insert(
            ticket.id.clone(),
            rec(
                workspace_root,
                "human_request_title_permission",
                &[("command", command.clone())],
            ),
        );
        guard.0.human_hints.insert(
            ticket.id.clone(),
            HumanHint {
                command,
                skipped,
                ..HumanHint::default()
            },
        );
    }
    let mut event = info_event(Some(&ticket.id), "escalation", reason);
    event.milestone_id = ticket.milestone_id.clone();
    event.state = Some(state_id.to_string());
    event.model = Some(state_model.to_string());
    event.tokens = Some(ts.context_tokens);
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))
}

/// The paths an agent asks for in a `scope_too_narrow: <paths>` reason (separated by spaces or
/// commas, backticks and quotes dropped); empty when the reason is not that request.
fn scope_request_paths(reason: &str) -> Vec<String> {
    let reason = reason.trim();
    let Some(rest) = reason
        .get(..human::SCOPE_REASON_PREFIX.len())
        .filter(|p| p.eq_ignore_ascii_case(human::SCOPE_REASON_PREFIX))
        .map(|_| &reason[human::SCOPE_REASON_PREFIX.len()..])
    else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for word in rest.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let word = crate::scope::normalize_path(word.trim_matches(|c| "`'\"".contains(c)));
        let looks_like_path = !word.is_empty()
            && !word.starts_with('/')
            && !word.split('/').any(|p| p == "..")
            && !word.contains(':')
            && (word.contains('/') || word.contains('.'));
        if looks_like_path && !out.contains(&word) && out.len() < 20 {
            out.push(word);
        }
    }
    out
}

/// A ticket needs paths outside its scope (the guard put changes back twice, or the agent asked):
/// the ticket blocks and a person gets one card to widen the scope or keep it narrow.
#[allow(clippy::too_many_arguments)]
fn raise_scope_card(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket: &Ticket,
    state_id: &str,
    state_model: &str,
    role_key: &str,
    wt_path: &Path,
    ts: &mut TicketRunState,
    scope: &crate::scope::Scope,
    paths: &[String],
    tier: &str,
    why_key: &str,
) -> Result<(), RunnerError> {
    let listed = paths.join(", ");
    let reason = rec(
        workspace_root,
        "scope_too_narrow_reason",
        &[
            ("paths", listed.clone()),
            ("scope", scope.display_name().to_string()),
            ("why", rec(workspace_root, why_key, &[])),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket.id.clone(),
            BoardKind::Attempt,
            role_key,
            rec(
                workspace_root,
                "attempt_scope_too_narrow",
                &[
                    ("paths", listed.clone()),
                    ("scope", scope.display_name().to_string()),
                ],
            ),
        )
        .model(state_model.to_string())
        .state(state_id.to_string())
        .meta("signal", "scope_too_narrow")
        .meta(
            "changed_files",
            changed_files_in_worktree(wt_path, workspace_root),
        ),
    );
    ts.status = TicketStatus::Blocked;
    ts.escalation = Some(EscalationRecord {
        ticket_id: ticket.id.clone(),
        kind: human::KIND_SCOPE_TOO_NARROW.into(),
        target_planning_state: None,
        reason: reason.clone(),
        resolved: false,
        resolution_note: None,
    });
    {
        let mut guard = lock_state(state_lock);
        guard
            .0
            .needs_human
            .insert(ticket.id.clone(), reason.clone());
        guard.0.human_hints.insert(
            ticket.id.clone(),
            HumanHint {
                paths: paths.to_vec(),
                tier: tier.to_string(),
                why: why_key.to_string(),
                ..HumanHint::default()
            },
        );
    }
    let mut event = info_event(Some(&ticket.id), "escalation", reason);
    event.milestone_id = ticket.milestone_id.clone();
    event.state = Some(state_id.to_string());
    event.model = Some(state_model.to_string());
    event.tokens = Some(ts.context_tokens);
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))
}

/// Whether a milestone check that ended `blocked`, `escalate_to_planning` or `regress` did so
/// because its agent was refused commands: ticket rules (see [`refusal_explains_stop`]), and a
/// `regress` counts when its stated reason names a refused command.
fn milestone_refusal_explains_stop(signal: &AgentSignal, denials: &[String]) -> bool {
    match signal {
        AgentSignal::Regress { reason, .. } if !reason.trim().is_empty() => refusal_explains_stop(
            &AgentSignal::Blocked {
                reason: reason.clone(),
                notes: None,
                kind: Some("regress".into()),
            },
            denials,
        ),
        AgentSignal::Regress { .. } => false,
        other => refusal_explains_stop(other, denials),
    }
}

/// Stop a milestone check on ONE permission card listing the commands its agent was refused
/// (with the allowable parts): the same card a ticket raises, for the milestone. Allowing the
/// commands, or any other answer, clears the block and the check is dispatched again.
#[allow(clippy::too_many_arguments)]
fn raise_milestone_permission_card(
    workspace_root: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    milestone_id: &str,
    state_id: &str,
    state_model: &str,
    role_key: &str,
    denied: &[String],
) -> Result<(), RunnerError> {
    let (listed, skipped) = permission_listing(denied);
    let command = listed.join(" ; ");
    let first = listed.first().cloned().unwrap_or_default();
    let others: Vec<String> = listed.iter().skip(1).cloned().collect();
    let subject = milestone_subject(milestone_id);
    let reason = rec(
        workspace_root,
        "needs_human_milestone_permission",
        &[
            ("command", first),
            ("others", others.join("`, `")),
            ("skipped", skipped.clone()),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            subject.clone(),
            BoardKind::Attempt,
            role_key,
            rec(
                workspace_root,
                "attempt_permission_milestone",
                &[("command", denied.join("`, `"))],
            ),
        )
        .model(state_model.to_string())
        .state(state_id.to_string())
        .meta("signal", "permission_denied"),
    );
    let mut event = milestone_event(
        milestone_id,
        "escalation",
        state_id,
        state_model,
        reason.clone(),
    );
    event.command = Some(command.clone());
    let mut guard = lock_state(state_lock);
    let (ref mut rs, ref mut dag) = *guard;
    mark_needs_human(
        workspace_root,
        rs,
        &PlanSubject::Milestone(milestone_id.to_string()),
        role_key,
        &reason,
    )?;
    rs.human_hints.insert(
        subject.clone(),
        HumanHint {
            command: command.clone(),
            skipped: skipped.clone(),
            ..HumanHint::default()
        },
    );
    let options = (1..=3)
        .map(|n| human::HumanOption {
            label: rec(
                workspace_root,
                &format!("human_option_permission_{n}"),
                &[("command", command.clone())],
            ),
            detail: String::new(),
        })
        .collect();
    let what = rec(
        workspace_root,
        "human_request_what_permission",
        &[("command", command.clone())],
    );
    let what = if skipped.is_empty() {
        what
    } else {
        format!(
            "{what} {}",
            rec(
                workspace_root,
                "human_request_permission_skipped",
                &[("skipped", skipped)],
            )
        )
    };
    human::raise(
        workspace_root,
        rs,
        dag,
        human::Spec {
            key: format!("{}{command}", human::PERMISSION_KEY_PREFIX),
            kind: human::KIND_PERMISSION,
            title: rec(
                workspace_root,
                "human_request_title_permission",
                &[("command", command.clone())],
            ),
            what,
            command,
            evidence: String::new(),
            base_evidence: String::new(),
            tried: vec![rec(workspace_root, "human_request_tried_permission", &[])],
            options,
            recommended: 1,
            tickets: vec![subject],
        },
    )?;
    rs.status = RunStatus::Blocked;
    record_event(workspace_root, rs, event)?;
    save_run_state(workspace_root, rs)?;
    Ok(())
}

/// Turn a worker that panicked or returned an error into a blocked ticket (escalation `kind`)
/// plus an error event, and persist both files. Neither kind is planner-resolvable.
fn block_ticket_after_worker_failure(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket_id: &str,
    kind: &str,
    reason: &str,
) -> Result<(), RunnerError> {
    let mut guard = lock_state(state_lock);
    let (ref mut rs, ref mut dag) = *guard;
    let reason = reason.to_string();
    let mut event = info_event(Some(ticket_id), "error", reason.clone());
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket_id,
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            rec(
                workspace_root,
                "blocked_for_human",
                &[("kind", kind.to_string()), ("reason", reason.to_string())],
            ),
        )
        .meta("escalation_kind", kind),
    );
    if let Some(ts) = rs.tickets.get_mut(ticket_id) {
        ts.status = TicketStatus::Blocked;
        ts.state_machine.clear_escalation();
        ts.escalation = Some(EscalationRecord {
            ticket_id: ticket_id.to_string(),
            kind: kind.into(),
            target_planning_state: None,
            reason,
            resolved: false,
            resolution_note: None,
        });
        event.state = Some(ts.state_machine.current_state().id.clone());
        event.model = Some(ts.resolved_model.clone());
    }
    if let Some(ticket) = dag.tickets.iter_mut().find(|t| t.id == ticket_id) {
        ticket.status = TicketStatus::Blocked;
        event.milestone_id = ticket.milestone_id.clone();
    }
    rs.updated_at_epoch_secs = now_epoch_secs();
    record_event(workspace_root, rs, event)?;
    save_run_state(workspace_root, rs)?;
    dag.save_to_file(dag_path)?;
    Ok(())
}

/// Rebuild a ticket's state machine from the current config, keeping its position by state ID
/// (or the nearest valid index when that ID no longer exists) plus its history and escalation.
fn refresh_state_machine_from_config(
    sm: &mut StateMachine,
    config: &PrismConfig,
    flow: Option<&str>,
) {
    let fresh = config.state_machines.flow(flow);
    if fresh.states.is_empty() {
        return;
    }
    let current_id = sm.states.get(sm.current_index).map(|s| s.id.clone());
    let new_index = current_id
        .and_then(|id| fresh.states.iter().position(|s| s.id == id))
        .unwrap_or_else(|| sm.current_index.min(fresh.states.len() - 1));
    sm.states = fresh.states.clone();
    sm.policy = fresh.policy;
    sm.current_index = new_index;
}

fn reconcile_recovered_state(
    recovered: &mut RunState,
    dag: &mut TicketDag,
    config: &PrismConfig,
) -> Result<(), RunnerError> {
    recovered.domain_profile = dag.resolved_domain_profile().to_string();

    for ticket in &mut dag.tickets {
        if let Some(ts) = recovered.tickets.get_mut(&ticket.id) {
            // Each ticket stores a copy of the state machine; refresh it so config edits
            // (`required_commands`, `model`, roles, ...) take effect on resume.
            refresh_state_machine_from_config(
                &mut ts.state_machine,
                config,
                ticket.flow.as_deref(),
            );
            // If user manually resolved or updated status in DAG (e.g. from Blocked -> Queued),
            // respect the cleared escalation.
            if ticket.status == TicketStatus::Queued
                && ts.status == TicketStatus::Blocked
                && ts.escalation.as_ref().map(|e| e.resolved).unwrap_or(false)
            {
                ts.status = TicketStatus::Queued;
            } else {
                ticket.status = ts.status;
                ticket.implementation_state = ts.state_machine.current_state().id.clone();
                if ts.worktree_branch.is_some() {
                    ticket.worktree_branch = ts.worktree_branch.clone();
                }
                ticket.model_assignment.context_tokens = ts.context_tokens;
            }
            ts.resolved_model = ticket_model(config, ticket);
        } else {
            recovered
                .tickets
                .insert(ticket.id.clone(), new_ticket_run_state(ticket, config)?);
        }
    }
    Ok(())
}

/// The ticket ids (other than `ticket_id`) that `text` names as whole words.
fn named_ticket_ids(dag: &TicketDag, ticket_id: &str, text: &str) -> Vec<String> {
    let words: Vec<&str> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | '.'))
        .map(|w| w.trim_matches(['-', '_', '.']))
        .collect();
    dag.tickets
        .iter()
        .filter(|t| t.id != ticket_id && words.iter().any(|w| w.eq_ignore_ascii_case(&t.id)))
        .map(|t| t.id.clone())
        .collect()
}

/// Whether `from` reaches `target` through `depends_on` (so `target` depending on `from` would
/// close a cycle).
fn depends_transitively(dag: &TicketDag, from: &str, target: &str) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack = vec![from];
    while let Some(id) = stack.pop() {
        if id == target {
            return true;
        }
        if !seen.insert(id) {
            continue;
        }
        if let Some(t) = dag.tickets.iter().find(|t| t.id == id) {
            stack.extend(t.depends_on.iter().map(String::as_str));
        }
    }
    false
}

/// Add the ticket(s) named in a `dependency` block to `ticket_id`'s `depends_on` (never a cycle,
/// never itself). Returns the ids it now waits on, or `None` when the text names no ticket that
/// can be waited for (the block then goes to a person as before). A named ticket that is already
/// done counts only the first time (the worktree just needs the integration branch merged in).
fn wire_dependency(
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket_id: &str,
    text: &str,
) -> Option<String> {
    let mut guard = lock_state(state_lock);
    let dag = &mut guard.1;
    let named = named_ticket_ids(dag, ticket_id, text);
    let mut waiting_on = Vec::new();
    for dep in named {
        let already = dag
            .tickets
            .iter()
            .find(|t| t.id == ticket_id)?
            .depends_on
            .contains(&dep);
        let done = dag
            .tickets
            .iter()
            .any(|t| t.id == dep && t.status.is_done());
        if depends_transitively(dag, &dep, ticket_id) {
            continue;
        }
        if already && done {
            continue;
        }
        if !already {
            dag.tickets
                .iter_mut()
                .find(|t| t.id == ticket_id)?
                .depends_on
                .push(dep.clone());
        }
        waiting_on.push(dep);
    }
    (!waiting_on.is_empty()).then(|| waiting_on.join(", "))
}

/// Merge the integration branch into a ticket's worktree (its own work committed first), so a
/// ticket that waited for another ticket's work has it. A conflict is aborted and left to the
/// merge step, which already handles it.
fn bring_integration_into_worktree(workspace_root: &Path, wt_path: &Path, ticket: &Ticket) {
    let integration = detect_git_branch(workspace_root).unwrap_or_else(|_| "master".into());
    let scope = load_scope(workspace_root, ticket.scope.as_deref());
    let _ = commit_worktree_changes(
        wt_path,
        &format!("wip({}): {}", ticket.id, ticket.title),
        scope.as_ref(),
    );
    if run_git_in(wt_path, &["merge", "--no-edit", &integration]).is_err() {
        let _ = run_git_in(wt_path, &["merge", "--abort"]);
    }
}

#[allow(clippy::too_many_arguments)]
fn execute_ticket_in_worktree<C>(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    worktree_mgr: &WorktreeManager,
    registry: &dyn HarnessRegistry,
    command_runner: &C,
    merge_lock: &Mutex<()>,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket: Ticket,
    mut ts: TicketRunState,
    domain_profile: &str,
    stop: &StopSignal<'_>,
) -> Result<(), RunnerError>
where
    C: CommandRunner + Sync,
{
    // Every command this ticket's steps and gates run sees the ticket's variables.
    let _ticket_env = crate::process_util::TicketEnvGuard::set(ticket_env_vars(&ticket));
    // 1. Prepare (or reuse on crash recovery) isolated git worktree
    let (wt_path, wt_branch) = {
        let _git_guard = lock_state(merge_lock);
        let expected_path = worktree_mgr.worktree_path_for(&ticket.id)?;
        let expected_branch = worktree_mgr.branch_for(&ticket.id)?;
        let pair = if expected_path.is_dir() {
            if std::mem::take(&mut ts.sync_base) {
                bring_integration_into_worktree(workspace_root, &expected_path, &ticket);
            }
            (expected_path, expected_branch)
        } else {
            let sparse =
                crate::scope::sparse_set_for(workspace_root, config, ticket.scope.as_deref())
                    .map_err(RunnerError::TicketAction)?;
            let info = worktree_mgr.prepare_with(&ticket.id, sparse.as_ref())?;
            // A new worktree is a new working copy: agents that knew the old one start fresh.
            ts.sessions.clear();
            (info.path, info.branch)
        };
        // Plans without `setup_commands` (older Node projects) share the workspace's
        // node_modules into the worktree by symlink. A plan with setup commands installs in
        // every checkout itself, so nothing is linked.
        #[cfg(unix)]
        {
            let root_nm = workspace_root.join("node_modules");
            let wt_nm = pair.0.join("node_modules");
            let has_setup_commands = !lock_state(state_lock).1.setup_commands.is_empty();
            if !has_setup_commands && root_nm.is_dir() && !wt_nm.exists() {
                let _ = std::os::unix::fs::symlink(&root_nm, &wt_nm);
            }
        }
        pair
    };

    ts.worktree_branch = Some(wt_branch.clone());
    ts.worktree_path = Some(wt_path.display().to_string());
    persist_ticket_update(
        workspace_root,
        dag_path,
        state_lock,
        &ts,
        Some(RunEvent {
            config: None,
            timestamp_epoch_secs: now_epoch_secs(),
            ticket_id: Some(ticket.id.clone()),
            milestone_id: ticket.milestone_id.clone(),
            event_type: "info".into(),
            state: Some(ts.state_machine.current_state().id.clone()),
            model: Some(ts.resolved_model.clone()),
            command: None,
            exit_code: None,
            tokens: Some(ts.context_tokens),
            usage: None,
            session: None,
            agent: None,
            estimated: false,
            message: format!(
                "Prepared isolated worktree {} on branch {}",
                wt_path.display(),
                wt_branch
            ),
        }),
    )?;

    // The plan's setup commands run once per worktree, before its first dispatch. Skeleton slices
    // create the very manifests those commands need (package.json, Cargo.toml), so they run none.
    // With a scaffold they exist already, so a skeleton slice runs the setup like any other.
    let setup_commands = {
        let guard = lock_state(state_lock);
        // Read with the commands under one lock: this worktree has exactly this setup.
        ts.setup_generation = guard.0.setup_generation;
        if ticket.kind == crate::dag::TicketKind::Skeleton && guard.1.scaffold.is_none() {
            Vec::new()
        } else {
            guard.1.setup_commands.clone()
        }
    };
    let setup_commands = with_scope_setup(
        setup_commands,
        load_scope(workspace_root, ticket.scope.as_deref()).as_ref(),
    );
    let setup_tracker = CommandTracker {
        workspace_root,
        state_lock,
        subject: ticket.id.clone(),
        label: "setup",
    };
    match run_setup_commands(
        command_runner,
        &setup_commands,
        &wt_path,
        Some(&setup_tracker),
    ) {
        Ok(logs) => {
            for log in logs {
                let mut event = info_event(
                    Some(&ticket.id),
                    "command_exit",
                    format!("setup command `{}` passed (exit 0)", log.command),
                );
                event.command = Some(log.command.clone());
                event.exit_code = log.exit_code;
                persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
            }
        }
        Err(failed) => {
            if shutdown_requested() {
                persist_ticket_update(workspace_root, dag_path, state_lock, &ts, None)?;
                return Ok(());
            }
            let reason = setup_failed_reason(workspace_root, &failed, "the ticket's worktree");
            ts.status = TicketStatus::Blocked;
            ts.last_command_logs = vec![failed.clone()];
            ts.escalation = Some(EscalationRecord {
                ticket_id: ticket.id.clone(),
                kind: "setup_failed".into(),
                target_planning_state: None,
                reason: reason.clone(),
                resolved: false,
                resolution_note: None,
            });
            let mut event = info_event(Some(&ticket.id), "escalation", reason);
            event.command = Some(failed.command.clone());
            event.exit_code = failed.exit_code;
            persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
            return Ok(());
        }
    }

    // 2. Drive the ticket through per-slice Implementation states (stopping before the milestone-only E2E state)
    let runner_cfg = config.runner_config();
    // Budget of completed agent dispatches. Harness retries, provider back-off retries,
    // merge-conflict requeues and merge-gate regressions do not consume it.
    let mut step_budget = runner_cfg.max_steps_per_ticket;
    let mut steps_used: usize = 0;
    let mut merge_conflict_retries: u32 = 0;
    let mut signal_format_retries: u32 = 0;
    let mut backoff_attempts: usize = 0;
    // Set after a failed resume: the same step is dispatched again as a fresh agent.
    let mut force_fresh = false;
    // Set when the harness refused a session ID PRISM chose: no sessions for the rest of this run
    // of the ticket.
    let mut sessions_disabled = false;
    // Harness crashes and timeouts of the current step on the current model (model escalation).
    let mut harness_failures: u32 = 0;
    while steps_used < step_budget {
        apply_inbox_requests(
            workspace_root,
            dag_path,
            config,
            state_lock,
            stop.inbox_pause,
            true,
        )?;
        if stop.requested() {
            persist_ticket_update(workspace_root, dag_path, state_lock, &ts, None)?;
            return Ok(());
        }
        // A pair that came back while this ticket was busy is used again from its next dispatch.
        service_usage_waits(workspace_root, dag_path, config, registry, state_lock, stop)?;
        // Something else may have blocked this ticket meanwhile (a usage wait that ran out).
        if lock_state(state_lock)
            .0
            .tickets
            .get(&ticket.id)
            .is_some_and(|shared| shared.status == TicketStatus::Blocked)
        {
            return Ok(());
        }

        let current_state = ts.state_machine.current_state().clone();
        let index_at_start = ts.state_machine.current_index;
        let step_kind = current_state.step_kind();
        // Where a failure of this step sends the ticket (named in the prompt's signal contract).
        let failure_route = failure_route_index(&ts.state_machine, step_kind);
        let implement_id = fail_target_index(&ts.state_machine.states, index_at_start)
            .filter(|idx| !ts.state_machine.states[*idx].is_milestone_scope())
            .map(|idx| ts.state_machine.states[idx].id.clone())
            .unwrap_or_else(|| implement_state_id(&ts.state_machine));

        // The ticket as the DAG has it now (the planner may have amended it, a user may have
        // reassigned it since the batch was built).
        let ticket = {
            let guard = lock_state(state_lock);
            guard
                .1
                .tickets
                .iter()
                .find(|t| t.id == ticket.id)
                .cloned()
                .unwrap_or_else(|| ticket.clone())
        };
        // A slice's own gate replaces the merge-gate state's commands for its review step; the
        // full gate still runs before the merge. Without one, a scoped ticket runs its scope's
        // ticket checks.
        let scope_now = load_scope(workspace_root, ticket.scope.as_deref());
        let step_checks: Vec<String> = if !ticket.gate_commands.is_empty() {
            ticket.gate_commands.clone()
        } else {
            scope_now
                .as_ref()
                .map(|s| s.checks.ticket.clone())
                .unwrap_or_default()
        };
        // The ticket's one check, shown verbatim to every agent of it: this step's own commands,
        // else (a build step) the ticket's gate, else the flow's merge gate. A test author's
        // step has none: its tests must fail.
        let ticket_check: Vec<String> = if !current_state.required_commands.is_empty()
            && !(current_state.is_merge_gate() && !step_checks.is_empty())
        {
            current_state.required_commands.clone()
        } else if current_state.has_role(StateRole::TestAuthor) {
            Vec::new()
        } else if !step_checks.is_empty() {
            step_checks.clone()
        } else {
            ts.state_machine
                .states
                .iter()
                .find(|s| s.is_merge_gate())
                .map(|s| s.required_commands.clone())
                .unwrap_or_default()
        };
        let current_state = if current_state.is_merge_gate() && !step_checks.is_empty() {
            StateDefinition {
                required_commands: step_checks,
                ..current_state
            }
        } else {
            current_state
        }
        .with_state_timeout();
        let assigned_model = ticket_model(config, &ticket);
        if assigned_model != ts.resolved_model {
            ts.resolved_model = assigned_model;
            ts.sessions.clear();
        }

        // Human-assigned ticket: PRISM never dispatches an agent to write the tests or the code.
        // The worktree is ready; the ticket waits (without blocking the run) for
        // `prism ticket submit`. QA findings and gate failures arrive here the same way.
        if ticket.assignee == Assignee::Human
            && (current_state.is_rework_target() || current_state.has_role(StateRole::TestAuthor))
        {
            ts.state_machine.current_index = rework_index(&ts.state_machine);
            let findings = ts.pending_resolution_note.take();
            ts.status = TicketStatus::AwaitingHuman;
            ts.awaiting_approval = None;
            let body = render_note(
                workspace_root,
                "board/human-assigned",
                &PromptData::new()
                    .opt(
                        "findings",
                        findings.as_deref().map(str::trim).filter(|f| !f.is_empty()),
                    )
                    .set("worktree", wt_path.display().to_string())
                    .set("branch", wt_branch.clone())
                    .set("ticket.id", ticket.id.clone())
                    .set("description", ticket.description.trim()),
            );
            post_board(
                workspace_root,
                BoardEntry::new(
                    ticket.id.clone(),
                    BoardKind::Comment,
                    ORCHESTRATOR_ROLE,
                    body,
                )
                .state(ts.state_machine.current_state().id.clone())
                .meta("outcome", "awaiting_human")
                .meta("worktree_path", wt_path.display().to_string())
                .meta("branch", wt_branch.clone()),
            );
            let mut event = info_event(
                Some(&ticket.id),
                "info",
                format!(
                    "{} is assigned to a human and waits for `prism ticket submit` (worktree {}, branch {wt_branch}){}",
                    ticket.id,
                    wt_path.display(),
                    findings
                        .as_deref()
                        .map(|f| format!(": {}", truncate_output(f, 400)))
                        .unwrap_or_default()
                ),
            );
            event.milestone_id = ticket.milestone_id.clone();
            event.state = Some(ts.state_machine.current_state().id.clone());
            persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
            return Ok(());
        }

        // Milestone-only Vision E2E is NEVER run per individual slice; if a ticket reaches the
        // milestone E2E state, it has already passed QA and is ready to merge & mark Verified.
        if current_state.is_milestone_scope() {
            match finalize_verified_slice(
                workspace_root,
                dag_path,
                config,
                worktree_mgr,
                command_runner,
                merge_lock,
                state_lock,
                &ticket,
                &mut ts,
                &wt_path,
                &wt_branch,
                &mut merge_conflict_retries,
            )? {
                FinalizeOutcome::Merged
                | FinalizeOutcome::Blocked
                | FinalizeOutcome::Interrupted
                | FinalizeOutcome::WaitingForBase => return Ok(()),
                FinalizeOutcome::ConflictRequeued => {
                    // Rework forced by a sibling's merge is free: grant the steps it costs.
                    step_budget += index_at_start.saturating_sub(ts.state_machine.current_index);
                    continue;
                }
            }
        }

        ts.status = if current_state.is_merge_gate() {
            TicketStatus::InQa
        } else {
            TicketStatus::InProgress
        };
        // The role of the dispatch: `high_stakes_review` when the reviewing step of this ticket
        // runs as that role (see `resolve_state_agent`), else the state's own role.
        let role_key_owned = if current_state.has_role(StateRole::Qa)
            && resolve_state_agent(config, &current_state, &ticket).role == HIGH_STAKES_ROLE
        {
            HIGH_STAKES_ROLE.to_string()
        } else {
            current_state.role_key()
        };
        let role_key = role_key_owned.as_str();
        let delivered_note = ts.pending_resolution_note.clone();

        // Steps without an agent produce their outcome here: a commands step from the exit codes
        // of its commands, a human gate from the human's decision (or it parks the ticket).
        let mut synthetic: Option<(AgentSignal, String)> = None;
        match step_kind {
            StepKind::Agent => {}
            StepKind::HumanGate => {
                let decision = ts
                    .gate_decision
                    .take()
                    .filter(|d| d.state_id == current_state.id);
                let Some(decision) = decision else {
                    let reject_route = failure_route
                        .map(|idx| ts.state_machine.states[idx].display_label().to_string());
                    park_at_human_gate(
                        workspace_root,
                        dag_path,
                        state_lock,
                        &ticket,
                        &mut ts,
                        &current_state,
                        reject_route,
                    )?;
                    return Ok(());
                };
                ts.awaiting_approval = None;
                let gate_data = PromptData::new()
                    .set("gate.label", current_state.display_label())
                    .set("note", decision.note.trim());
                let signal = if decision.approved {
                    AgentSignal::Advance {
                        setup_commands_add: Vec::new(),
                        same_failure_as_last: false,
                        target_state: None,
                        summary: render_note(workspace_root, "notes/gate-approved", &gate_data),
                        notes: None,
                    }
                } else {
                    AgentSignal::Regress {
                        target_state: String::new(),
                        reason: render_note(workspace_root, "notes/gate-rejected", &gate_data),
                        notes: None,
                        scope: None,
                    }
                };
                synthetic = Some((signal, "human".to_string()));
            }
            StepKind::Commands => {
                let mut failure: Option<String> = None;
                let mut failed_log: Option<CommandExecutionLog> = None;
                ts.last_command_logs.clear();
                let commands = current_state
                    .required_commands
                    .iter()
                    .map(|c| (c, false))
                    .chain(
                        current_state
                            .required_failing_commands
                            .iter()
                            .map(|c| (c, true)),
                    );
                for (cmd_str, must_fail) in commands {
                    if !must_fail && deferred_to_merge_gate(config, &current_state, cmd_str) {
                        let mut event = info_event(
                            Some(&ticket.id),
                            "command_deferred",
                            format!(
                                "required command `{}` of step '{}' deferred to the merge gate (it runs once, there)",
                                crate::cmdspec::command_of(cmd_str),
                                current_state.id
                            ),
                        );
                        event.milestone_id = ticket.milestone_id.clone();
                        event.state = Some(current_state.id.clone());
                        event.command = Some(crate::cmdspec::command_of(cmd_str).to_string());
                        persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(event),
                        )?;
                        continue;
                    }
                    let log = CommandTracker {
                        workspace_root,
                        state_lock,
                        subject: ticket.id.clone(),
                        label: if must_fail {
                            "must-fail command"
                        } else {
                            "required command"
                        },
                    }
                    .run(
                        command_runner,
                        &expand_scope_placeholders(
                            workspace_root,
                            &wt_path,
                            scope_now.as_ref(),
                            cmd_str,
                        ),
                        &wt_path,
                    );
                    if shutdown_requested() {
                        persist_ticket_update(workspace_root, dag_path, state_lock, &ts, None)?;
                        return Ok(());
                    }
                    // A must-fail command passes only with a real non-zero exit.
                    let ok = if must_fail {
                        !log.success && log.exit_code.is_some()
                    } else {
                        log.success
                    };
                    adopt_pack_alerts(state_lock);
                    let (gate, verdict) = match (must_fail, ok) {
                        (false, true) => ("required command", "passed"),
                        (false, false) => ("required command", "failed"),
                        (true, true) => ("must-fail command", "failed as required"),
                        (true, false) => ("must-fail command", "did not fail"),
                    };
                    let mut event = info_event(
                        Some(&ticket.id),
                        "command_exit",
                        format!(
                            "{gate} `{}` of step '{}' {verdict} ({}){}",
                            log.command,
                            current_state.id,
                            log_exit_text(workspace_root, &log),
                            if ok {
                                String::new()
                            } else {
                                format!(": {}", command_output_note(workspace_root, &log))
                            }
                        ),
                    );
                    event.milestone_id = ticket.milestone_id.clone();
                    event.state = Some(current_state.id.clone());
                    event.command = Some(log.command.clone());
                    event.exit_code = log.exit_code;
                    event.tokens = Some(ts.context_tokens);
                    ts.last_command_logs.push(log.clone());
                    post_gate(
                        workspace_root,
                        &ticket.id,
                        &current_state.id,
                        gate,
                        &log,
                        ok,
                        verdict,
                    );
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                    if !ok {
                        if !must_fail
                            && base::park_if_base_broken(
                                workspace_root,
                                dag_path,
                                worktree_mgr,
                                command_runner,
                                state_lock,
                                &mut ts,
                                &current_state.required_commands,
                                &log,
                            )?
                        {
                            return Ok(());
                        }
                        failure = Some(render_note(
                            workspace_root,
                            "notes/command-failed",
                            &PromptData::new()
                                .flag("must_fail", must_fail)
                                .flag("timed_out", log.timed_out_after_secs.is_some())
                                .set("command", log.command.clone())
                                .set("exit_code", log_exit_text(workspace_root, &log))
                                .set("step.label", current_state.display_label())
                                .set("output", command_output_note(workspace_root, &log)),
                        ));
                        failed_log = Some(log);
                        break;
                    }
                }
                ts.push_run(StepRun {
                    state_id: current_state.id.clone(),
                    model: "commands".into(),
                    result: if failed_log.is_some() {
                        "failed"
                    } else {
                        "passed"
                    }
                    .into(),
                    command: failed_log
                        .as_ref()
                        .map(|l| l.command.clone())
                        .unwrap_or_default(),
                    exit_code: failed_log.as_ref().and_then(|l| l.exit_code),
                    log: failed_log
                        .as_ref()
                        .and_then(|l| l.log_file.as_deref())
                        .map(|f| workspace_relative(workspace_root, f)),
                    ..StepRun::default()
                });
                let signal = match failure {
                    None => AgentSignal::Advance {
                        setup_commands_add: Vec::new(),
                        same_failure_as_last: false,
                        target_state: None,
                        summary: format!(
                            "'{}' passed ({} command(s))",
                            current_state.display_label(),
                            current_state.required_commands.len()
                                + current_state.required_failing_commands.len()
                        ),
                        notes: None,
                    },
                    Some(reason) => {
                        // A failed commands step costs a step, so a loop of failing steps ends
                        // at the step cap even when no agent is involved.
                        steps_used += 1;
                        AgentSignal::Regress {
                            target_state: String::new(),
                            reason,
                            notes: None,
                            scope: None,
                        }
                    }
                };
                synthetic = Some((signal, "commands".to_string()));
            }
        }

        // Set when screening changed what an agent's signal means (see `crate::screening`).
        let mut screened_kind: Option<&'static str> = None;
        let mut environment_display: Option<String> = None;
        let (output_signal, attempt_id, changed_files, state_model, denials) = if let Some((
            signal,
            actor,
        )) = synthetic
        {
            (
                signal,
                None,
                changed_files_in_worktree(&wt_path, workspace_root),
                actor,
                Vec::new(),
            )
        } else {
            // The agent for this step: the role's own pair, or its fallback while that pair is out of
            // usage. With neither, the ticket waits (it is not dispatched, so it burns no retries).
            // Model escalation: a rung start or planner churn promotes the ticket before this
            // dispatch; a promotion the ticket already carries is applied to the agent.
            let escalation_ctx = escalate::Ctx::new(
                workspace_root,
                dag_path,
                config,
                registry,
                state_lock,
                &ticket,
            );
            if escalate::consider(
                &escalation_ctx,
                &mut ts,
                &current_state,
                crate::escalation::Event::Dispatch,
            )? == escalate::Outcome::Card
            {
                return Ok(());
            }
            escalate::drop_if_unusable(&escalation_ctx, &mut ts, &current_state)?;
            let agent = escalate::apply_to_agent(
                &escalation_ctx,
                &ts,
                &current_state,
                resolve_state_agent(config, &current_state, &ticket),
            );
            // A fallback target that cannot be used (model denied or unlisted, harness not
            // installed) is skipped like one that is out of usage.
            let choice = {
                let guard = lock_state(state_lock);
                crate::agents::choose_agent_checked(
                    config,
                    &agent,
                    &|pair| find_usage_wait(config, &guard.0, pair).is_some(),
                    &|pair| escalate::fallback_usable(&escalation_ctx, pair),
                )
            };
            let (pair, on_fallback) = match choice {
                AgentChoice::Run { pair, fallback } => (pair, fallback),
                AgentChoice::Wait { waiting_on } => {
                    if park_ticket_for_usage(
                        workspace_root,
                        dag_path,
                        config,
                        state_lock,
                        &mut ts,
                        &waiting_on,
                    )? {
                        return Ok(());
                    }
                    // The pair came back between the check and now.
                    continue;
                }
            };
            let adapter = match registry.adapter(&pair.harness) {
                Ok(adapter) => adapter,
                Err(err) => {
                    let reason = rec(
                        workspace_root,
                        "reason_harness_not_started",
                        &[
                            ("harness", pair.harness.to_string()),
                            ("state_id", current_state.id.to_string()),
                            ("role_key", role_key.to_string()),
                            ("err", err.to_string()),
                        ],
                    );
                    ts.status = TicketStatus::Blocked;
                    ts.escalation = Some(EscalationRecord {
                        ticket_id: ticket.id.clone(),
                        kind: "blocked".into(),
                        target_planning_state: None,
                        reason: reason.clone(),
                        resolved: false,
                        resolution_note: None,
                    });
                    let mut event = info_event(Some(&ticket.id), "error", reason);
                    event.milestone_id = ticket.milestone_id.clone();
                    event.state = Some(current_state.id.clone());
                    event.model = Some(pair.model.clone());
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                    return Ok(());
                }
            };
            if cost_cannot_be_counted(workspace_root, config, &lock_state(state_lock).0, &pair) {
                let reason = rec(
                    workspace_root,
                    "reason_cost_cannot_be_counted",
                    &[
                        ("pair", pair.label().to_string()),
                        ("state_id", current_state.id.to_string()),
                    ],
                );
                ts.status = TicketStatus::Blocked;
                ts.escalation = Some(EscalationRecord {
                    ticket_id: ticket.id.clone(),
                    kind: "blocked".into(),
                    target_planning_state: None,
                    reason: reason.clone(),
                    resolved: false,
                    resolution_note: None,
                });
                let mut event = info_event(Some(&ticket.id), "error", reason);
                event.milestone_id = ticket.milestone_id.clone();
                event.state = Some(current_state.id.clone());
                event.model = Some(pair.model.clone());
                persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                return Ok(());
            }
            if ts.waiting_for_usage.take().is_some() {
                clear_ticket_waiting(&mut lock_state(state_lock).0, &ticket.id);
            }
            let agent_use = AgentUse::new(&pair, on_fallback);
            crate::prompts::begin_read_log();
            let state_model = pair.model.clone();
            ts.attempts += 1;

            // Long-lived sessions: when this role already spoke for this ticket, continue that
            // agent's session with a short delta prompt instead of briefing a fresh agent. A session
            // is never resumed on a different harness or model.
            let session_support = adapter.session_support();
            let session_role = runner_cfg.session_reuse == SessionReuse::Resume
                && !sessions_disabled
                && session_support != SessionSupport::None
                && current_state.is_resumable();
            let dispatch_started = now_epoch_secs();
            let resume_from: Option<(SessionRecord, u64)> = ts
                .sessions
                .get(role_key)
                .filter(|_| session_role && !force_fresh)
                .and_then(|session| {
                    let idle = dispatch_started.saturating_sub(session.last_used_epoch_secs);
                    (session.dispatches > 0
                        && !session.session_id.trim().is_empty()
                        && session.model == state_model
                        && (session.harness.is_empty() || session.harness == pair.harness)
                        && idle <= runner_cfg.resume_max_idle_secs
                        && session.last_context_tokens <= runner_cfg.resume_max_context_tokens)
                        .then(|| (session.clone(), idle))
                });
            let dispatch_session: Option<String> = match &resume_from {
                Some((session, _)) => Some(session.session_id.clone()),
                // Create-or-reuse harnesses get the ID of the session to create up front.
                None if session_role && session_support == SessionSupport::ClientChosen => {
                    Some(new_session_id())
                }
                None => None,
            };

            let board = read_board(workspace_root).unwrap_or_default();
            let board_seen = board_cursor(&board);
            // A build step that ran before for this ticket: a rework round.
            let is_rework = !current_state.has_role(StateRole::Qa)
                && ts.runs.iter().any(|r| r.state_id == current_state.id);
            let mut board_ctx = ticket_board_context(state_lock, &ticket);
            let labels = crate::prompts::labels(workspace_root);
            let prompt = match &resume_from {
                Some((session, _)) => {
                    board_ctx.thread_heading =
                        labels.get("thread_resumed").cloned().unwrap_or_default();
                    let updates = render_resume_sections_with(
                        &board,
                        &board_ctx,
                        session.board_cursor.as_deref(),
                        session.last_used_epoch_secs,
                        role_key,
                        runner_cfg.thread_budget_chars,
                        &labels,
                    );
                    build_resume_prompt(&ResumePrompt {
                        root: workspace_root,
                        ticket: &ticket,
                        state: &current_state,
                        resolution_note: delivered_note.as_deref(),
                        implement_state_id: &implement_id,
                        can_regress: failure_route.is_some(),
                        is_rework,
                        updates: &updates,
                    })
                }
                None => {
                    let agent_spec_content =
                        load_agent_spec_for(workspace_root, &current_state, role_key);
                    let project_summary =
                        lock_state(state_lock).1.summary_for_prompts().to_string();
                    let thread_block = render_prompt_sections_with(
                        &board,
                        &board_ctx,
                        runner_cfg.thread_budget_chars,
                        &labels,
                    );
                    let spec_path = Some(config.planning.spec_path.trim())
                        .filter(|p| !p.is_empty() && wt_path.join(p).is_file());
                    let ui_guide = lock_state(state_lock).1.conventions.ui_guide.clone();
                    let design = crate::design::context(
                        &config.design_config(),
                        &ui_guide,
                        domain_profile,
                        &wt_path,
                        workspace_root,
                    );
                    build_slice_prompt(&SlicePrompt {
                        root: workspace_root,
                        ticket: &ticket,
                        state: &current_state,
                        agent_spec: agent_spec_content.as_deref(),
                        domain_profile,
                        project_summary: &project_summary,
                        resolution_note: delivered_note.as_deref(),
                        implement_state_id: &implement_id,
                        can_regress: failure_route.is_some(),
                        is_rework,
                        check: &ticket_check,
                        regress_targets: &regress_targets(&ts.state_machine),
                        spec_path,
                        thread: &thread_block,
                        design: &design,
                    })
                }
            };

            let advisor_label = config
                .models_config()
                .resolve_advisor_model()
                .filter(|a| !a.eq_ignore_ascii_case(&state_model))
                .map(|a| format!(" (advisor: {a})"))
                .unwrap_or_default();

            persist_ticket_update(
                workspace_root,
                dag_path,
                state_lock,
                &ts,
                Some(RunEvent {
                    config: None,
                    timestamp_epoch_secs: now_epoch_secs(),
                    ticket_id: Some(ticket.id.clone()),
                    milestone_id: ticket.milestone_id.clone(),
                    event_type: "info".into(),
                    state: Some(current_state.id.clone()),
                    model: Some(state_model.clone()),
                    command: None,
                    exit_code: None,
                    tokens: Some(ts.context_tokens),
                    usage: None,
                    session: None,
                    agent: None,
                    estimated: false,
                    message: format!(
                        "Dispatching {} ({}) to {}{}{} in {}{}",
                        ticket.id,
                        current_state.id,
                        state_model,
                        if on_fallback {
                            format!(
                                " on {} (fallback: {} is out of usage)",
                                pair.harness,
                                agent.pair.label()
                            )
                        } else {
                            String::new()
                        },
                        advisor_label,
                        wt_path.display(),
                        match &resume_from {
                            Some((session, idle)) =>
                                format!(" (resuming session {}, idle {idle}s)", session.session_id),
                            None => String::new(),
                        }
                    ),
                }),
            )?;

            let visual_tier = if current_state.is_rework_target() {
                "slice_mini_visual_check"
            } else {
                "none"
            };

            let invocation = HarnessInvocation {
                working_dir: wt_path.clone(),
                prompt,
                model: Some(state_model.clone()),
                skill_file: None,
                env: vec![
                    ("PRISM_TICKET_ID".into(), ticket.id.clone()),
                    (
                        "PRISM_SCRATCH".into(),
                        crate::scratch::worktree_dir(&wt_path).display().to_string(),
                    ),
                    ("PRISM_STATE_ID".into(), current_state.id.clone()),
                    (
                        "PRISM_SCOPE".into(),
                        ticket.scope.clone().unwrap_or_default(),
                    ),
                    ("PRISM_DOMAIN_PROFILE".into(), domain_profile.to_string()),
                    ("PRISM_MODEL".into(), state_model.clone()),
                    ("PRISM_HARNESS".into(), pair.harness.clone()),
                    ("PRISM_ROLE".into(), role_key.to_string()),
                    ("PRISM_VISUAL_TIER".into(), visual_tier.to_string()),
                    (
                        "PRISM_EXECUTION_PHASE".into(),
                        "slice_implementation".to_string(),
                    ),
                    (
                        "PRISM_WORKSPACE_ROOT".into(),
                        workspace_root.display().to_string(),
                    ),
                ]
                .into_iter()
                .chain(scoped_git_env(workspace_root, ticket.scope.as_deref()))
                .collect(),
                resume_session: dispatch_session.clone(),
            };

            {
                let mut guard = lock_state(state_lock);
                guard.0.dispatching.insert(ticket.id.clone());
                guard.0.active_steps.retain(|a| a.ticket_id != ticket.id);
                guard.0.active_steps.push(ActiveStep::agent(
                    &ticket.id,
                    &current_state.id,
                    &format!("{} / {}", pair.harness, state_model),
                    now_epoch_secs(),
                ));
                let _ = save_run_state(workspace_root, &guard.0);
            }
            let invoked = adapter.invoke(&invocation);
            // The agent's whole output, for the person to review: one file per dispatch.
            let agent_log = save_log(
                workspace_root,
                &ticket.id,
                &current_state.id,
                "-agent",
                &agent_output_text(&invoked),
            )
            .map(|file| workspace_relative(workspace_root, &file.display().to_string()));
            ts.push_run(StepRun {
                log: agent_log,
                state_id: current_state.id.clone(),
                model: state_model.clone(),
                result: match &invoked {
                    Ok(out) => out.signal.kind().to_string(),
                    Err(_) => "error".into(),
                },
                exit_code: match &invoked {
                    Ok(out) => out.exit_code,
                    Err(HarnessError::NonZeroExit { exit_code, .. }) => *exit_code,
                    Err(_) => None,
                },
                ..StepRun::default()
            });
            warn_oversized_dir(
                workspace_root,
                config,
                &wt_path.join(crate::scratch::WORKTREE_SCRATCH_REL_DIR),
                &format!(
                    "{}/{}",
                    workspace_relative(workspace_root, &wt_path.display().to_string()),
                    crate::scratch::WORKTREE_SCRATCH_REL_DIR
                ),
                &ticket.id,
            );
            {
                let mut guard = lock_state(state_lock);
                guard.0.dispatching.remove(&ticket.id);
                guard.0.active_steps.retain(|a| a.ticket_id != ticket.id);
                let _ = save_run_state(workspace_root, &guard.0);
            }
            // The implement step finished its turn but, even after one retry asking for nothing
            // but the JSON line, still ended without a signal: small models often report success
            // in prose ("All checks are green ..."). The work is in the worktree and the following
            // steps verify it, so hand it on instead of discarding it; a reviewer sends it back if
            // it is not done.
            let invoked = match invoked {
                Err(HarnessError::MissingSignal { stdout })
                    if signal_format_retries >= 1
                        && !shutdown_requested()
                        && step_kind == StepKind::Agent
                        && current_state.id == implement_state_id(&ts.state_machine)
                        && ts.state_machine.current_index + 1 < ts.state_machine.states.len()
                        && !stdout.trim().is_empty() =>
                {
                    let mut event = info_event(
                        Some(&ticket.id),
                        "info",
                        format!(
                            "{} ({}) ended without a JSON signal again after {signal_format_retries} retry; its work goes on to be verified by the next step.",
                            ticket.id, current_state.id
                        ),
                    );
                    event.milestone_id = ticket.milestone_id.clone();
                    event.state = Some(current_state.id.clone());
                    event.model = Some(state_model.clone());
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                    Ok(crate::harness::HarnessOutput {
                        exit_code: Some(0),
                        signal: AgentSignal::Advance {
                            target_state: None,
                            summary: format!(
                                "(no JSON signal; summary from the agent's last output) {}",
                                tail_output(&stdout, 400)
                            ),
                            notes: None,
                            setup_commands_add: Vec::new(),
                            same_failure_as_last: false,
                        },
                        stdout,
                        stderr: String::new(),
                        usage: None,
                        session_id: dispatch_session.clone(),
                        permission_denials: Vec::new(),
                    })
                }
                other => other,
            };
            let output = match invoked {
                Ok(out) => {
                    signal_format_retries = 0;
                    backoff_attempts = 0;
                    harness_failures = 0;
                    force_fresh = false;
                    out
                }
                Err(err) => {
                    // PRISM itself is stopping (Ctrl-C): the agent was killed on purpose. Leave the
                    // ticket in progress so the next run resumes it instead of blocking it.
                    if shutdown_requested() {
                        // The step did not finish and does not count: it is dispatched again on
                        // the next run, in the same agent session when the harness has one.
                        ts.attempts = ts.attempts.saturating_sub(1);
                        if session_role && resume_from.is_none() {
                            if let Some(id) = dispatch_session.clone() {
                                ts.sessions.insert(
                                    role_key.to_string(),
                                    SessionRecord {
                                        session_id: id,
                                        last_used_epoch_secs: now_epoch_secs(),
                                        dispatches: 1,
                                        last_context_tokens: 0,
                                        model: state_model.clone(),
                                        harness: pair.harness.clone(),
                                        board_cursor: board_seen.clone(),
                                    },
                                );
                            }
                        }
                        let mut event = info_event(
                            Some(&ticket.id),
                            "interrupted",
                            format!(
                                "Interrupted {} in step '{}' ({}): the step is requeued and will be redone{} on the next run.",
                                ticket.id,
                                current_state.id,
                                pair.harness,
                                if ts.sessions.contains_key(role_key) {
                                    " in the same agent session where possible"
                                } else {
                                    ""
                                }
                            ),
                        );
                        event.state = Some(current_state.id.clone());
                        persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(event),
                        )?;
                        return Ok(());
                    }

                    // A usage limit: keep the raw evidence the moment it is seen (once per episode;
                    // the back-off retries that follow would only repeat it).
                    let usage_limit =
                        usage_limit_from_error(workspace_root, &err, now_epoch_secs());
                    if let Some(limit) = usage_limit.as_ref().filter(|_| backoff_attempts == 0) {
                        if let Some(probe) = capture_usage_limit(
                            workspace_root,
                            config,
                            registry,
                            &pair,
                            Some(role_key),
                            Some(&ticket.id),
                            &err,
                            limit,
                        )
                        .cross_check
                        {
                            account_probe(state_lock, &probe);
                        }
                    }

                    // A resume that fails (unknown or expired session, harness that cannot resume)
                    // falls back to a fresh agent with the full prompt in this same step. It costs
                    // neither the step budget nor a harness retry.
                    if let Some((session, idle)) = resume_from
                        .as_ref()
                        .filter(|_| resume_failed(workspace_root, &err))
                    {
                        ts.sessions.remove(role_key);
                        ts.attempts = ts.attempts.saturating_sub(1);
                        force_fresh = true;
                        let message = rec(
                            workspace_root,
                            "resume_failed",
                            &[
                                ("role_key", role_key.to_string()),
                                ("session_id", session.session_id.to_string()),
                                ("ticket_id", ticket.id.to_string()),
                                ("idle", idle.to_string()),
                                ("error", tail_output(&err.to_string(), 400).to_string()),
                            ],
                        );
                        post_board(
                            workspace_root,
                            BoardEntry::new(
                                ticket.id.clone(),
                                BoardKind::Comment,
                                ORCHESTRATOR_ROLE,
                                message.clone(),
                            )
                            .state(current_state.id.clone())
                            .meta("outcome", "resume_failed"),
                        );
                        let mut event = info_event(Some(&ticket.id), "info", message);
                        event.milestone_id = ticket.milestone_id.clone();
                        event.state = Some(current_state.id.clone());
                        event.model = Some(state_model.clone());
                        persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(event),
                        )?;
                        continue;
                    }

                    // Stopped by the per-dispatch budget: like the step cap, the ticket is too big
                    // for one dispatch. The planner re-scopes it; this is not a harness crash.
                    if let HarnessError::BudgetExceeded {
                        limit_usd, usage, ..
                    } = &err
                    {
                        let reason = render_note(
                            workspace_root,
                            "reasons/budget-stop",
                            &PromptData::new()
                                .set("state.id", current_state.id.clone())
                                .set(
                                    "limit",
                                    limit_usd.map(|l| format!("{l:.2}")).unwrap_or_default(),
                                ),
                        );
                        if let Some(usage) = usage {
                            let mut guard = lock_state(state_lock);
                            let priced =
                                priced_usage(workspace_root, config, &guard.0, &agent_use, usage);
                            accumulate_usage(&mut guard.0, &agent_use, role_key, &priced);
                            ts.cost_micro_usd =
                                ts.cost_micro_usd.saturating_add(priced.cost_micro_usd);
                        }
                        post_board(
                            workspace_root,
                            BoardEntry::new(
                                ticket.id.clone(),
                                BoardKind::Attempt,
                                role_key,
                                rec(workspace_root, "attempt_budget_exceeded", &[]),
                            )
                            .model(state_model.clone())
                            .state(current_state.id.clone())
                            .meta("signal", "budget_exceeded")
                            .meta(
                                "changed_files",
                                changed_files_in_worktree(&wt_path, workspace_root),
                            ),
                        );
                        ts.status = TicketStatus::Blocked;
                        ts.escalation = Some(EscalationRecord {
                            ticket_id: ticket.id.clone(),
                            kind: "budget_exceeded".into(),
                            target_planning_state: Some("decomposition".into()),
                            reason: reason.clone(),
                            resolved: false,
                            resolution_note: None,
                        });
                        let mut event = info_event(Some(&ticket.id), "escalation", reason);
                        event.milestone_id = ticket.milestone_id.clone();
                        event.state = Some(current_state.id.clone());
                        event.model = Some(state_model.clone());
                        event.tokens = Some(ts.context_tokens);
                        event.usage = usage.clone();
                        persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(event),
                        )?;
                        return Ok(());
                    }

                    // The harness refused a session ID PRISM chose for a first dispatch: carry on
                    // without sessions rather than block the ticket on an optional feature.
                    if resume_from.is_none()
                        && dispatch_session.is_some()
                        && resume_failed(workspace_root, &err)
                    {
                        sessions_disabled = true;
                        ts.sessions.remove(role_key);
                        ts.attempts = ts.attempts.saturating_sub(1);
                        let message = rec(
                            workspace_root,
                            "sessions_disabled",
                            &[
                                ("ticket_id", ticket.id.to_string()),
                                ("role_key", role_key.to_string()),
                                ("error", tail_output(&err.to_string(), 400).to_string()),
                            ],
                        );
                        post_board(
                            workspace_root,
                            BoardEntry::new(
                                ticket.id.clone(),
                                BoardKind::Comment,
                                ORCHESTRATOR_ROLE,
                                message.clone(),
                            )
                            .state(current_state.id.clone())
                            .meta("outcome", "sessions_disabled"),
                        );
                        let mut event = info_event(Some(&ticket.id), "info", message);
                        event.milestone_id = ticket.milestone_id.clone();
                        event.state = Some(current_state.id.clone());
                        event.model = Some(state_model.clone());
                        persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(event),
                        )?;
                        continue;
                    }

                    // Model escalation. A review step that lost its signal twice (the retry asking
                    // for only the JSON line failed too), or a local model that crashed or timed
                    // out twice on this step, asks a person to run it on the next rung.
                    {
                        let lost_signal = matches!(
                            err,
                            HarnessError::MissingSignal { .. } | HarnessError::InvalidSignal { .. }
                        );
                        let crashed = matches!(
                            err,
                            HarnessError::NonZeroExit { .. } | HarnessError::SpawnFailed { .. }
                        ) && usage_limit.is_none()
                            && !harness_error_is_provider_unavailable(workspace_root, &err);
                        if crashed {
                            harness_failures += 1;
                        }
                        let event = if lost_signal && usage_limit.is_none() {
                            Some(crate::escalation::Event::SignalLost {
                                consecutive: signal_format_retries + 1,
                            })
                        } else if crashed {
                            Some(crate::escalation::Event::HarnessFailed {
                                consecutive: harness_failures,
                            })
                        } else {
                            None
                        };
                        if let Some(event) = event {
                            let escalation_ctx = escalate::Ctx::new(
                                workspace_root,
                                dag_path,
                                config,
                                registry,
                                state_lock,
                                &ticket,
                            );
                            if escalate::consider(&escalation_ctx, &mut ts, &current_state, event)?
                                == escalate::Outcome::Card
                            {
                                return Ok(());
                            }
                        }
                    }

                    let is_retryable_harness_err = matches!(
                        err,
                        crate::harness::HarnessError::MissingSignal { .. }
                            | crate::harness::HarnessError::InvalidSignal { .. }
                            | crate::harness::HarnessError::NonZeroExit {
                                exit_code: Some(143 | 137),
                                ..
                            }
                    );
                    if is_retryable_harness_err
                        && usage_limit.is_none()
                        && signal_format_retries < 2
                    {
                        signal_format_retries += 1;
                        ts.pending_resolution_note = Some(render_note(
                            workspace_root,
                            "notes/harness-retry",
                            &PromptData::new()
                                .set("attempt", signal_format_retries.to_string())
                                .set("max_attempts", "2")
                                .set("state.id", current_state.id.clone())
                                // Structured parts; the template words them.
                                .flag(
                                    "no_signal",
                                    matches!(err, HarnessError::MissingSignal { .. }),
                                )
                                .flag(
                                    "invalid_signal",
                                    matches!(err, HarnessError::InvalidSignal { .. }),
                                )
                                .flag("killed", matches!(err, HarnessError::NonZeroExit { .. }))
                                .set(
                                    "exit_code",
                                    match &err {
                                        HarnessError::NonZeroExit { exit_code, .. } => {
                                            exit_text(*exit_code)
                                        }
                                        _ => String::new(),
                                    },
                                )
                                .set(
                                    "output",
                                    match &err {
                                        HarnessError::MissingSignal { stdout } => {
                                            tail_output(stdout, 400)
                                        }
                                        HarnessError::InvalidSignal { raw, .. } => {
                                            tail_output(raw, 400)
                                        }
                                        HarnessError::NonZeroExit { stderr, .. } => {
                                            tail_output(stderr, 400)
                                        }
                                        _ => String::new(),
                                    },
                                )
                                .flag("can_regress", failure_route.is_some())
                                .set("regress_target", implement_id.clone()),
                        ));
                        persist_ticket_update(
                        workspace_root,
                        dag_path,
                        state_lock,
                        &ts,
                        Some(RunEvent {
                            config: None,
                            timestamp_epoch_secs: now_epoch_secs(),
                            ticket_id: Some(ticket.id.clone()),
                            milestone_id: ticket.milestone_id.clone(),
                            event_type: "info".into(),
                            state: Some(current_state.id.clone()),
                            model: Some(state_model.clone()),
                            command: None,
                            exit_code: None,
                            tokens: Some(ts.context_tokens),
                            usage: None,
                            session: None,
                            agent: None,
                            estimated: false,
                            message: format!(
                                "Retrying {} ({}) after transient harness/signal interruption (attempt {signal_format_retries}/2): {err}",
                                ticket.id, current_state.id
                            ),
                        }),
                    )?;
                        continue;
                    }

                    // Provider rate limit / overload / quota / expired login: wait and retry before
                    // giving up, so a temporary outage does not stop an unattended run.
                    let provider_unavailable =
                        harness_error_is_provider_unavailable(workspace_root, &err);
                    if provider_unavailable {
                        if let Some(&delay_secs) = runner_cfg.backoff_secs.get(backoff_attempts) {
                            backoff_attempts += 1;
                            persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(RunEvent {
                                config: None,
                                timestamp_epoch_secs: now_epoch_secs(),
                                ticket_id: Some(ticket.id.clone()),
                                milestone_id: ticket.milestone_id.clone(),
                                event_type: "info".into(),
                                state: Some(current_state.id.clone()),
                                model: Some(state_model.clone()),
                                command: None,
                                exit_code: None,
                                tokens: Some(ts.context_tokens),
                                usage: None,
                                session: None,
                                agent: None,
                                estimated: false,
                                message: format!(
                                    "Provider unavailable for {} ({}); backing off {delay_secs}s before retry {backoff_attempts}/{}: {}",
                                    ticket.id,
                                    current_state.id,
                                    runner_cfg.backoff_secs.len(),
                                    tail_output(&err.to_string(), 400)
                                ),
                            }),
                        )?;
                            sleep_unless_stopped(Duration::from_secs(delay_secs), stop);
                            continue;
                        }
                    }

                    // Out of usage for longer than the back-off covers: the pair is marked exhausted
                    // until its resume time. Nothing is dispatched to it meanwhile; this ticket goes
                    // round again and gets the role's fallback pair, or waits.
                    if let Some(limit) = usage_limit {
                        let wait = {
                            let mut guard = lock_state(state_lock);
                            mark_pair_exhausted(&mut guard.0, config, &pair, &limit)
                        };
                        ts.attempts = ts.attempts.saturating_sub(1);
                        backoff_attempts = 0;
                        let message = format!(
                            "{} is out of usage ({}); no further dispatches go to it {}.",
                            pair.label(),
                            truncate_output(&limit.reason, 300),
                            usage_wait_until(
                                workspace_root,
                                wait.resume_at_epoch_secs,
                                wait.next_probe_at_epoch_secs
                            )
                        );
                        let mut event = info_event(Some(&ticket.id), "usage_wait", message);
                        event.milestone_id = ticket.milestone_id.clone();
                        event.state = Some(current_state.id.clone());
                        event.model = Some(state_model.clone());
                        event.agent = Some(agent_use.clone());
                        persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(event),
                        )?;
                        continue;
                    }

                    // Harness error (crash, non-zero exit, or repeated missing/invalid structured signal) pauses ticket cleanly
                    let (kind, reason) = if provider_unavailable {
                        (
                            "harness_unavailable",
                            rec(
                                workspace_root,
                                "reason_provider_unavailable",
                                &[
                                    ("state_id", current_state.id.to_string()),
                                    ("retries", runner_cfg.backoff_secs.len().to_string()),
                                    ("err", err.to_string()),
                                ],
                            ),
                        )
                    } else {
                        (
                            "blocked",
                            rec(
                                workspace_root,
                                "reason_harness_failed",
                                &[
                                    ("state_id", current_state.id.to_string()),
                                    ("err", err.to_string()),
                                ],
                            ),
                        )
                    };
                    ts.status = TicketStatus::Blocked;
                    ts.escalation = Some(EscalationRecord {
                        ticket_id: ticket.id.clone(),
                        kind: kind.into(),
                        target_planning_state: None,
                        reason: reason.clone(),
                        resolved: false,
                        resolution_note: None,
                    });
                    persist_ticket_update(
                        workspace_root,
                        dag_path,
                        state_lock,
                        &ts,
                        Some(RunEvent {
                            config: None,
                            timestamp_epoch_secs: now_epoch_secs(),
                            ticket_id: Some(ticket.id.clone()),
                            milestone_id: ticket.milestone_id.clone(),
                            event_type: "error".into(),
                            state: Some(current_state.id.clone()),
                            model: Some(state_model.clone()),
                            command: None,
                            exit_code: None,
                            tokens: Some(ts.context_tokens),
                            usage: None,
                            session: None,
                            agent: None,
                            estimated: false,
                            message: reason,
                        }),
                    )?;
                    return Ok(());
                }
            };

            // A completed agent dispatch is the only thing that consumes the step budget.
            steps_used += 1;

            // Clear any one-shot resolution note once delivered to the agent
            ts.pending_resolution_note = None;

            // Token accounting: real usage when the harness reports it, else a marked estimate.
            let usage = dispatch_usage(&output, &invocation.prompt);

            // Remember the session this role now has for the ticket (or forget a dead one).
            let session_id = output.session_id.clone().or(dispatch_session.clone());
            let session_use = SessionUse {
                resumed: resume_from.is_some(),
                idle_secs: resume_from.as_ref().map(|(_, idle)| *idle),
                session_id: session_id.clone(),
            };
            if session_role {
                match session_id.filter(|id| !id.trim().is_empty()) {
                    Some(id) => {
                        let earlier = resume_from
                            .as_ref()
                            .filter(|(session, _)| session.session_id == id)
                            .map(|(session, _)| session.dispatches)
                            .unwrap_or(0);
                        ts.sessions.insert(
                            role_key.to_string(),
                            SessionRecord {
                                session_id: id,
                                last_used_epoch_secs: now_epoch_secs(),
                                dispatches: earlier + 1,
                                last_context_tokens: usage.context_tokens(),
                                model: state_model.clone(),
                                harness: pair.harness.clone(),
                                board_cursor: board_seen.clone(),
                            },
                        );
                    }
                    None => {
                        ts.sessions.remove(role_key);
                    }
                }
            }
            let added_tokens = if usage.estimated {
                extract_or_estimate_tokens(&output.stdout, &invocation.prompt)
            } else {
                // New context this dispatch produced; cache reads re-count context already seen.
                usage
                    .input_tokens
                    .saturating_add(usage.output_tokens)
                    .saturating_add(usage.cache_creation_input_tokens) as usize
            };
            ts.context_tokens = ts.context_tokens.saturating_add(added_tokens);
            let dispatch_cfg = {
                let mut guard = lock_state(state_lock);
                let priced = priced_usage(workspace_root, config, &guard.0, &agent_use, &usage);
                ts.cost_micro_usd = ts.cost_micro_usd.saturating_add(priced.cost_micro_usd);
                accumulate_usage(&mut guard.0, &agent_use, role_key, &priced);
                dispatch_config(
                    workspace_root,
                    config,
                    &mut guard.0,
                    &pair.harness,
                    &state_model,
                )?
            };
            persist_ticket_update(
                workspace_root,
                dag_path,
                state_lock,
                &ts,
                Some(RunEvent {
                    config: Some(dispatch_cfg),
                    timestamp_epoch_secs: now_epoch_secs(),
                    ticket_id: Some(ticket.id.clone()),
                    milestone_id: ticket.milestone_id.clone(),
                    event_type: "usage".into(),
                    state: Some(current_state.id.clone()),
                    model: Some(state_model.clone()),
                    command: None,
                    exit_code: None,
                    tokens: Some(usage.total_tokens() as usize),
                    estimated: usage.estimated,
                    message: format!(
                        "{}{}{}",
                        usage_message(&ticket.id, &current_state.id, &state_model, &usage),
                        match session_use.idle_secs {
                            Some(idle) => format!(" [resumed session, idle {idle}s]"),
                            None => String::new(),
                        },
                        if on_fallback {
                            format!(" [fallback on {}]", pair.harness)
                        } else {
                            String::new()
                        }
                    ),
                    usage: Some(usage),
                    session: Some(session_use),
                    agent: Some(agent_use.clone()),
                }),
            )?;

            // Board: what this dispatch did and which files the ticket has changed so far, plus the
            // agent's own note for other agents.
            let changed_files = changed_files_in_worktree(&wt_path, workspace_root);
            let attempt_id = post_board(
                workspace_root,
                BoardEntry::new(
                    ticket.id.clone(),
                    BoardKind::Attempt,
                    role_key,
                    rec(
                        workspace_root,
                        "attempt",
                        &[
                            ("signal", output.signal.kind().to_string()),
                            ("text", output.signal.text().trim().to_string()),
                        ],
                    ),
                )
                .model(state_model.clone())
                .state(current_state.id.clone())
                .meta("signal", output.signal.kind())
                .meta("dispatch", ts.attempts as u64)
                .meta("harness", pair.harness.clone())
                .meta("fallback", on_fallback)
                .meta("changed_files", changed_files.clone()),
            )
            .map(|entry| entry.id);
            if let Some(notes) = output.signal.notes() {
                post_board(
                    workspace_root,
                    BoardEntry::new(ticket.id.clone(), BoardKind::Comment, role_key, notes)
                        .model(state_model.clone())
                        .state(current_state.id.clone()),
                );
            }
            // Commands the harness refused during this dispatch. A refusal alone changes nothing:
            // the agent is told and usually adapts. It is recorded, and a card is raised only when
            // the same command is refused again in the next dispatch or the step ends blocked.
            let denials: Vec<String> = {
                let mut seen: Vec<String> = Vec::new();
                for d in &output.permission_denials {
                    if !seen.contains(&d.command) {
                        seen.push(d.command.clone());
                    }
                }
                seen
            };
            let repeated_denial = denials.iter().any(|c| ts.last_denied.contains(c));
            // The same refusals as the previous dispatch of this step add nothing to the board.
            let already_noted = !denials.is_empty() && ts.last_denied == denials;
            ts.last_denied = denials.clone();
            if !denials.is_empty() {
                let note = rec(
                    workspace_root,
                    "permission_denials_noted",
                    &[("commands", denial_list(&denials))],
                );
                if !already_noted {
                    post_board(
                        workspace_root,
                        BoardEntry::new(
                            ticket.id.clone(),
                            BoardKind::Comment,
                            ORCHESTRATOR_ROLE,
                            note.clone(),
                        )
                        .model(state_model.clone())
                        .state(current_state.id.clone())
                        .meta("outcome", "permission_denials"),
                    );
                }
                let mut event = info_event(Some(&ticket.id), "info", note);
                event.milestone_id = ticket.milestone_id.clone();
                event.state = Some(current_state.id.clone());
                event.model = Some(state_model.clone());
                persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                if repeated_denial {
                    raise_permission_card(
                        workspace_root,
                        dag_path,
                        state_lock,
                        &ticket,
                        &current_state.id,
                        &state_model,
                        role_key,
                        &wt_path,
                        &mut ts,
                        &denials,
                    )?;
                    return Ok(());
                }
            }
            // An agent naming a state that does not exist (or is not reachable) must not stop the run.
            let output_signal = normalize_signal(&ts.state_machine, output.signal);
            // Deterministic backstop: a declared deviation never advances, and a problem with
            // the machine goes to a person.
            let output_signal = if step_kind == StepKind::Agent {
                let markers = crate::screening::Markers::load(workspace_root);
                let author =
                    if current_state.has_role(StateRole::Qa) || role_key == HIGH_STAKES_ROLE {
                        crate::screening::Author::Reviewer
                    } else {
                        crate::screening::Author::Implementer
                    };
                match crate::screening::screen(&markers, &output_signal, author) {
                    crate::screening::Screen::Pass => output_signal,
                    crate::screening::Screen::Deviation { marker, text } => {
                        let reason = render_note(
                            workspace_root,
                            "reasons/declared-deviation",
                            &PromptData::new()
                                .set("role", role_key.to_string())
                                .set("state.id", current_state.id.clone())
                                .set("marker", marker)
                                .set("text", text.trim().to_string()),
                        );
                        screened_kind = Some(crate::screening::KIND_DECLARED_DEVIATION);
                        AgentSignal::EscalateToPlanning {
                            target_planning_state: "spec_prd".into(),
                            reason,
                            notes: None,
                        }
                    }
                    crate::screening::Screen::Decision => {
                        screened_kind = Some(crate::screening::KIND_DECISION);
                        output_signal
                    }
                    crate::screening::Screen::Environment {
                        marker,
                        reason,
                        from_advance,
                    } => {
                        screened_kind = Some(crate::screening::KIND_ENVIRONMENT_BLOCKER);
                        environment_display = Some(render_note(
                            workspace_root,
                            "reasons/environment-blocker",
                            &PromptData::new().set("reason", reason.trim().to_string()),
                        ));
                        let detail = render_note(
                            workspace_root,
                            "reasons/environment-blocker-detail",
                            &PromptData::new()
                                .set("marker", marker)
                                .set("reason", reason.trim().to_string()),
                        );
                        if from_advance {
                            AgentSignal::EscalateToPlanning {
                                target_planning_state: "spec_prd".into(),
                                reason: detail,
                                notes: None,
                            }
                        } else {
                            match output_signal {
                                AgentSignal::Blocked { notes, kind, .. } => AgentSignal::Blocked {
                                    reason: detail,
                                    notes,
                                    kind,
                                },
                                AgentSignal::EscalateToPlanning {
                                    target_planning_state,
                                    notes,
                                    ..
                                } => AgentSignal::EscalateToPlanning {
                                    target_planning_state,
                                    reason: detail,
                                    notes,
                                },
                                other => other,
                            }
                        }
                    }
                }
            } else {
                output_signal
            };
            (
                output_signal,
                attempt_id,
                changed_files,
                state_model,
                denials,
            )
        };

        // The changed-paths guard: whatever a scoped ticket's agent changed outside the scope's
        // `change` tier is put back before anything is committed, and an advance becomes a
        // regress that names the files.
        let output_signal = match (step_kind, scope_now.clone()) {
            (StepKind::Agent, Some(scope)) => {
                let stray =
                    crate::scope::revert_outside_change(&wt_path, &scope).map_err(|stderr| {
                        RunnerError::Git {
                            command: "scope guard".into(),
                            stderr,
                        }
                    })?;
                if stray.is_empty() {
                    output_signal
                } else {
                    let note = outside_scope_note(workspace_root, &scope, &stray);
                    ts.scope_guard_hits += 1;
                    let mut event = info_event(Some(&ticket.id), "scope_guard", note.clone());
                    event.milestone_id = ticket.milestone_id.clone();
                    event.state = Some(current_state.id.clone());
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                    // The second time the same ticket is put back, it is not a slip: a person
                    // decides whether the scope is too narrow.
                    if ts.scope_guard_hits >= 2 {
                        raise_scope_card(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ticket,
                            &current_state.id,
                            &state_model,
                            role_key,
                            &wt_path,
                            &mut ts,
                            &scope,
                            &stray,
                            "change",
                            "scope_why_strays",
                        )?;
                        return Ok(());
                    }
                    if matches!(output_signal, AgentSignal::Advance { .. }) {
                        AgentSignal::Regress {
                            target_state: String::new(),
                            reason: note,
                            notes: None,
                            scope: None,
                        }
                    } else {
                        output_signal
                    }
                }
            }
            _ => output_signal,
        };

        // An agent that says the scope is too narrow (`escalate_to_planning`, reason
        // `scope_too_narrow: <paths>`) gets a request for a person, not a planner pass.
        if let (StepKind::Agent, Some(scope), AgentSignal::EscalateToPlanning { reason, .. }) =
            (step_kind, scope_now.as_ref(), &output_signal)
        {
            let paths = scope_request_paths(reason);
            if !paths.is_empty() {
                raise_scope_card(
                    workspace_root,
                    dag_path,
                    state_lock,
                    &ticket,
                    &current_state.id,
                    &state_model,
                    role_key,
                    &wt_path,
                    &mut ts,
                    scope,
                    &paths,
                    "read",
                    "scope_why_asked",
                )?;
                return Ok(());
            }
        }

        // The step ended blocked or escalated after the agent was refused commands. An agent that
        // states its own reason keeps its own route (the refusals stay a note on the ticket); the
        // refusal is the likely cause, and gets a card, only when the reason names a refused
        // command or states nothing.
        if !denials.is_empty() && refusal_explains_stop(&output_signal, &denials) {
            raise_permission_card(
                workspace_root,
                dag_path,
                state_lock,
                &ticket,
                &current_state.id,
                &state_model,
                role_key,
                &wt_path,
                &mut ts,
                &denials,
            )?;
            return Ok(());
        }

        // Model escalation, T3: an implementer's advance that says this is the same failure as
        // last time, after the same gate failed in consecutive rounds, waits for a person to
        // approve running the same step again on the next rung of its ladder.
        if step_kind == StepKind::Agent
            && current_state.is_rework_target()
            && ts.gate_failure.as_ref().is_some_and(|g| g.repeats >= 2)
            && matches!(
                output_signal,
                AgentSignal::Advance {
                    same_failure_as_last: true,
                    ..
                }
            )
        {
            let escalation_ctx = escalate::Ctx::new(
                workspace_root,
                dag_path,
                config,
                registry,
                state_lock,
                &ticket,
            );
            let gate_repeats = ts.gate_failure.as_ref().map(|g| g.repeats).unwrap_or(0);
            if escalate::consider(
                &escalation_ctx,
                &mut ts,
                &current_state,
                crate::escalation::Event::Advanced {
                    same_failure_as_last: true,
                    gate_repeats,
                },
            )? == escalate::Outcome::Card
            {
                return Ok(());
            }
        }

        // Prove red: `required_failing_commands` must exit NON-zero before an Advance is accepted.
        if step_kind == StepKind::Agent
            && matches!(output_signal, AgentSignal::Advance { .. })
            && !current_state.required_failing_commands.is_empty()
        {
            let mut not_red: Option<CommandExecutionLog> = None;
            ts.last_command_logs.clear();
            for cmd_str in &current_state.required_failing_commands {
                let log = CommandTracker {
                    workspace_root,
                    state_lock,
                    subject: ticket.id.clone(),
                    label: "must-fail command",
                }
                .run(command_runner, cmd_str, &wt_path);
                if shutdown_requested() {
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, None)?;
                    return Ok(());
                }
                // Only a real non-zero exit proves red; a timeout or spawn failure proves nothing.
                let proved_red = !log.success && log.exit_code.is_some();
                let event = RunEvent {
                    config: None,
                    timestamp_epoch_secs: now_epoch_secs(),
                    ticket_id: Some(ticket.id.clone()),
                    milestone_id: ticket.milestone_id.clone(),
                    event_type: "command_exit".into(),
                    state: Some(current_state.id.clone()),
                    model: Some(state_model.clone()),
                    command: Some(log.command.clone()),
                    exit_code: log.exit_code,
                    tokens: Some(ts.context_tokens),
                    usage: None,
                    session: None,
                    agent: None,
                    estimated: false,
                    message: if proved_red {
                        format!(
                            "required_failing_command `{}` failed as required ({})",
                            log.command,
                            log_exit_text(workspace_root, &log)
                        )
                    } else {
                        format!(
                            "required_failing_command `{}` did not fail ({}); advance refused",
                            log.command,
                            log_exit_text(workspace_root, &log)
                        )
                    },
                };
                ts.last_command_logs.push(log.clone());
                post_gate(
                    workspace_root,
                    &ticket.id,
                    &current_state.id,
                    "must-fail command",
                    &log,
                    proved_red,
                    if proved_red {
                        "failed as required"
                    } else {
                        "did not fail; advance refused"
                    },
                );
                persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                if !proved_red {
                    not_red = Some(log);
                    break;
                }
            }

            if let Some(passed) = not_red {
                let detail = if passed.exit_code == Some(0) {
                    format!("`{}` exited 0", passed.command)
                } else {
                    format!(
                        "`{}` did not run to completion: {}",
                        passed.command,
                        command_output_note(workspace_root, &passed)
                    )
                };
                // Do not advance; re-dispatch the same state with the explanation.
                ts.pending_resolution_note = Some(render_note(
                    workspace_root,
                    "notes/must-fail-refused",
                    &PromptData::new()
                        .set("state.id", current_state.id.clone())
                        .flag("exited_zero", passed.exit_code == Some(0))
                        .flag("timed_out", passed.timed_out_after_secs.is_some())
                        .set("exit_code", log_exit_text(workspace_root, &passed))
                        .set("command", passed.command.clone())
                        .set("stderr", command_output_note(workspace_root, &passed))
                        .set(
                            "commands",
                            current_state.required_failing_commands.join("`, `"),
                        ),
                ));
                persist_ticket_update(
                    workspace_root,
                    dag_path,
                    state_lock,
                    &ts,
                    Some(RunEvent {
                        config: None,
                        timestamp_epoch_secs: now_epoch_secs(),
                        ticket_id: Some(ticket.id.clone()),
                        milestone_id: ticket.milestone_id.clone(),
                        event_type: "info".into(),
                        state: Some(current_state.id.clone()),
                        model: Some(state_model.clone()),
                        command: Some(passed.command.clone()),
                        exit_code: passed.exit_code,
                        tokens: Some(ts.context_tokens),
                        usage: None,
                        session: None,
                        agent: None,
                        estimated: false,
                        message: format!(
                            "Refused advance out of '{}' for {}: {detail}. Re-dispatching the same state.",
                            current_state.id, ticket.id
                        ),
                    }),
                )?;
                continue;
            }
        }

        // Enforce `required_commands` BEFORE allowing any forward Advance transition
        if step_kind == StepKind::Agent
            && matches!(output_signal, AgentSignal::Advance { .. })
            && !current_state.required_commands.is_empty()
        {
            let mut failed_cmd: Option<CommandExecutionLog> = None;
            ts.last_command_logs.clear();

            for cmd_str in &current_state.required_commands {
                if deferred_to_merge_gate(config, &current_state, cmd_str) {
                    let mut event = info_event(
                        Some(&ticket.id),
                        "command_deferred",
                        format!(
                            "required_command `{}` deferred to the merge gate (it runs once, there)",
                            crate::cmdspec::command_of(cmd_str)
                        ),
                    );
                    event.milestone_id = ticket.milestone_id.clone();
                    event.state = Some(current_state.id.clone());
                    event.command = Some(crate::cmdspec::command_of(cmd_str).to_string());
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                    continue;
                }
                let log = CommandTracker {
                    workspace_root,
                    state_lock,
                    subject: ticket.id.clone(),
                    label: "required command",
                }
                .run(
                    command_runner,
                    &expand_scope_placeholders(
                        workspace_root,
                        &wt_path,
                        scope_now.as_ref(),
                        cmd_str,
                    ),
                    &wt_path,
                );
                if shutdown_requested() {
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, None)?;
                    return Ok(());
                }
                let ok = log.success;
                let event = RunEvent {
                    config: None,
                    timestamp_epoch_secs: now_epoch_secs(),
                    ticket_id: Some(ticket.id.clone()),
                    milestone_id: ticket.milestone_id.clone(),
                    event_type: "command_exit".into(),
                    state: Some(current_state.id.clone()),
                    model: Some(state_model.clone()),
                    command: Some(log.command.clone()),
                    exit_code: log.exit_code,
                    tokens: Some(ts.context_tokens),
                    usage: None,
                    session: None,
                    agent: None,
                    estimated: false,
                    message: if ok {
                        format!("required_command `{}` passed (exit 0)", log.command)
                    } else {
                        format!(
                            "required_command `{}` failed ({}): {}",
                            log.command,
                            log_exit_text(workspace_root, &log),
                            command_output_note(workspace_root, &log)
                        )
                    },
                };
                ts.last_command_logs.push(log.clone());
                post_gate(
                    workspace_root,
                    &ticket.id,
                    &current_state.id,
                    "required command",
                    &log,
                    ok,
                    if ok { "passed" } else { "failed" },
                );
                persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;

                if !ok {
                    failed_cmd = Some(log);
                    break;
                }
            }

            if let Some(failed) = failed_cmd {
                // The same command failing on the integration branch is not this ticket's fault.
                if base::park_if_base_broken(
                    workspace_root,
                    dag_path,
                    worktree_mgr,
                    command_runner,
                    state_lock,
                    &mut ts,
                    &current_state.required_commands,
                    &failed,
                )? {
                    return Ok(());
                }
                let reason = render_note(
                    workspace_root,
                    "reasons/required-command-failed",
                    &PromptData::new()
                        .set("state.id", current_state.id.clone())
                        .flag("timed_out", failed.timed_out_after_secs.is_some())
                        .set("command", failed.command.clone())
                        .set("exit_code", log_exit_text(workspace_root, &failed))
                        .set("stderr", command_output_note(workspace_root, &failed)),
                );
                ts.status = TicketStatus::Blocked;
                ts.escalation = Some(EscalationRecord {
                    ticket_id: ticket.id.clone(),
                    kind: "required_command_failed".into(),
                    target_planning_state: None,
                    reason: reason.clone(),
                    resolved: false,
                    resolution_note: None,
                });
                persist_ticket_update(
                    workspace_root,
                    dag_path,
                    state_lock,
                    &ts,
                    Some(RunEvent {
                        config: None,
                        timestamp_epoch_secs: now_epoch_secs(),
                        ticket_id: Some(ticket.id.clone()),
                        milestone_id: ticket.milestone_id.clone(),
                        event_type: "escalation".into(),
                        state: Some(current_state.id.clone()),
                        model: Some(state_model.clone()),
                        command: Some(failed.command),
                        exit_code: failed.exit_code,
                        tokens: Some(ts.context_tokens),
                        usage: None,
                        session: None,
                        agent: None,
                        estimated: false,
                        message: reason,
                    }),
                )?;
                return Ok(());
            }
        }

        // The high-stakes reviewer found a problem outside this slice: the planner plans the fix,
        // the ticket waits for it (no failure is counted) and is reviewed again afterwards.
        if step_kind == StepKind::Agent
            && current_state.is_merge_gate()
            && role_key == HIGH_STAKES_ROLE
            && output_signal.is_plan_scope()
        {
            review::hold_ticket_for_review(
                workspace_root,
                dag_path,
                state_lock,
                &mut ts,
                &ticket,
                role_key,
                &state_model,
                output_signal.text(),
            )?;
            return Ok(());
        }

        // Strict deterministic transition via StateMachine::apply_signal
        let signal = output_signal;
        match &signal {
            AgentSignal::EscalateToPlanning {
                target_planning_state,
                reason,
                ..
            } => {
                let target_plan = target_planning_state.clone();
                let esc_reason = reason.clone();
                ts.state_machine.apply_signal(signal)?;
                ts.status = TicketStatus::Blocked;
                ts.escalation = Some(EscalationRecord {
                    ticket_id: ticket.id.clone(),
                    kind: screened_kind.unwrap_or("escalate_to_planning").into(),
                    target_planning_state: Some(target_plan.clone()),
                    reason: esc_reason.clone(),
                    resolved: false,
                    resolution_note: None,
                });
                persist_ticket_update(
                    workspace_root,
                    dag_path,
                    state_lock,
                    &ts,
                    Some(RunEvent {
                        config: None,
                        timestamp_epoch_secs: now_epoch_secs(),
                        ticket_id: Some(ticket.id.clone()),
                        milestone_id: ticket.milestone_id.clone(),
                        event_type: "escalation".into(),
                        state: Some(current_state.id.clone()),
                        model: Some(state_model.clone()),
                        command: None,
                        exit_code: None,
                        tokens: Some(ts.context_tokens),
                        usage: None,
                        session: None,
                        agent: None,
                        estimated: false,
                        message: format!("Escalated to planning::{target_plan}: {esc_reason}"),
                    }),
                )?;
                hand_screened_escalation_on(
                    workspace_root,
                    state_lock,
                    &ticket.id,
                    role_key,
                    screened_kind,
                    environment_display.as_deref(),
                    &esc_reason,
                )?;
                return Ok(());
            }
            AgentSignal::Blocked {
                reason,
                kind,
                notes,
            } => {
                let blk_reason = reason.clone();
                // Needs another ticket's work that is not here yet: wire the dependency, park the
                // ticket uncharged and let it run again once that ticket is verified. No card.
                if kind
                    .as_deref()
                    .is_some_and(|k| k.trim().eq_ignore_ascii_case("dependency"))
                {
                    let text = format!("{reason}\n{}", notes.as_deref().unwrap_or_default());
                    if let Some(waiting_on) = wire_dependency(state_lock, &ticket.id, &text) {
                        ts.status = TicketStatus::Queued;
                        ts.sync_base = true;
                        ts.escalation = None;
                        let note = rec(
                            workspace_root,
                            "parked_on_dependency",
                            &[("ticket", waiting_on), ("reason", blk_reason.clone())],
                        );
                        post_board(
                            workspace_root,
                            BoardEntry::new(
                                ticket.id.clone(),
                                BoardKind::Comment,
                                ORCHESTRATOR_ROLE,
                                note.clone(),
                            )
                            .state(current_state.id.clone())
                            .meta("outcome", "parked_on_dependency"),
                        );
                        let mut event = info_event(Some(&ticket.id), "info", note);
                        event.milestone_id = ticket.milestone_id.clone();
                        event.state = Some(current_state.id.clone());
                        event.model = Some(state_model.clone());
                        persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(event),
                        )?;
                        return Ok(());
                    }
                }
                ts.state_machine.apply_signal(signal)?;
                ts.status = TicketStatus::Blocked;
                ts.escalation = Some(EscalationRecord {
                    ticket_id: ticket.id.clone(),
                    kind: screened_kind.unwrap_or("blocked").into(),
                    target_planning_state: None,
                    reason: blk_reason.clone(),
                    resolved: false,
                    resolution_note: None,
                });
                persist_ticket_update(
                    workspace_root,
                    dag_path,
                    state_lock,
                    &ts,
                    Some(RunEvent {
                        config: None,
                        timestamp_epoch_secs: now_epoch_secs(),
                        ticket_id: Some(ticket.id.clone()),
                        milestone_id: ticket.milestone_id.clone(),
                        event_type: "escalation".into(),
                        state: Some(current_state.id.clone()),
                        model: Some(state_model.clone()),
                        command: None,
                        exit_code: None,
                        tokens: Some(ts.context_tokens),
                        usage: None,
                        session: None,
                        agent: None,
                        estimated: false,
                        message: format!("Ticket blocked: {blk_reason}"),
                    }),
                )?;
                hand_screened_escalation_on(
                    workspace_root,
                    state_lock,
                    &ticket.id,
                    role_key,
                    screened_kind,
                    environment_display.as_deref(),
                    &blk_reason,
                )?;
                return Ok(());
            }
            AgentSignal::Advance {
                summary,
                target_state,
                setup_commands_add,
                ..
            } => {
                let summary_text = summary.clone();
                let from_id = current_state.id.clone();
                if step_kind == StepKind::Commands {
                    // The gate passes: its failure history starts over.
                    ts.gate_failure = None;
                }
                register_setup_commands(
                    workspace_root,
                    &ticket,
                    &mut ts,
                    &current_state.id,
                    setup_commands_add,
                    &wt_path,
                );
                // Where the ticket goes next: back to the state a repair step was entered from,
                // else the state the agent named (already checked against the transition
                // policy), else the next state on the way forward (repair steps are skipped).
                let repair_return = ts
                    .repair_return
                    .remove(&current_state.id)
                    .and_then(|id| ts.state_machine.index_of(&id).ok());
                let target_index: Option<usize> = repair_return
                    .or_else(|| {
                        target_state
                            .as_deref()
                            .and_then(|id| ts.state_machine.index_of(id).ok())
                    })
                    .or_else(|| {
                        (index_at_start + 1..ts.state_machine.states.len())
                            .find(|i| !is_repair_step(&ts.state_machine.states, *i))
                    });
                if step_kind == StepKind::Agent && current_state.is_rework_target() {
                    // The merge handoff carries what the implementer built, not the summary of a
                    // later merge-conflict resolution.
                    let conflict_rework = std::mem::take(&mut ts.conflict_rework);
                    if !(conflict_rework && ts.last_implement_summary.is_some()) {
                        ts.last_implement_summary = Some(summary_text.clone());
                    }
                }
                if step_kind == StepKind::Agent && current_state.is_merge_gate() {
                    let mut review = BoardEntry::new(
                        ticket.id.clone(),
                        BoardKind::Review,
                        role_key,
                        rec(
                            workspace_root,
                            "review_approved",
                            &[("summary", summary_text.trim().to_string())],
                        ),
                    )
                    .model(state_model.clone())
                    .state(current_state.id.clone())
                    .meta("outcome", "approved")
                    .meta("changed_files", changed_files.clone());
                    if let Some(id) = attempt_id.as_deref() {
                        review = review.meta("attempt_id", id);
                    }
                    post_board(workspace_root, review);
                }

                let Some(target_index) = target_index else {
                    // Last per-ticket state (a flow without a trailing milestone-scope state).
                    match finalize_verified_slice(
                        workspace_root,
                        dag_path,
                        config,
                        worktree_mgr,
                        command_runner,
                        merge_lock,
                        state_lock,
                        &ticket,
                        &mut ts,
                        &wt_path,
                        &wt_branch,
                        &mut merge_conflict_retries,
                    )? {
                        FinalizeOutcome::Merged
                        | FinalizeOutcome::Blocked
                        | FinalizeOutcome::Interrupted
                        | FinalizeOutcome::WaitingForBase => return Ok(()),
                        FinalizeOutcome::ConflictRequeued => {
                            // The dispatch that led here is not counted, and the rework the
                            // requeue forces is granted on top of the budget.
                            steps_used = steps_used.saturating_sub(1);
                            step_budget +=
                                index_at_start.saturating_sub(ts.state_machine.current_index);
                            continue;
                        }
                    }
                };

                let next_state_id = ts
                    .state_machine
                    .force_transition(target_index, summary_text.clone())?
                    .id
                    .clone();
                persist_ticket_update(
                    workspace_root,
                    dag_path,
                    state_lock,
                    &ts,
                    Some(RunEvent {
                        config: None,
                        timestamp_epoch_secs: now_epoch_secs(),
                        ticket_id: Some(ticket.id.clone()),
                        milestone_id: ticket.milestone_id.clone(),
                        event_type: "state_transition".into(),
                        state: Some(next_state_id.clone()),
                        model: Some(state_model.clone()),
                        command: None,
                        exit_code: None,
                        tokens: Some(ts.context_tokens),
                        usage: None,
                        session: None,
                        agent: None,
                        estimated: false,
                        message: format!("{from_id} -> {next_state_id}: {summary_text}"),
                    }),
                )?;

                // Passing the merge gate (or reaching the milestone-scope tail) merges the slice
                // and cleans its worktree.
                if current_state.is_merge_gate()
                    || ts.state_machine.current_state().is_milestone_scope()
                {
                    match finalize_verified_slice(
                        workspace_root,
                        dag_path,
                        config,
                        worktree_mgr,
                        command_runner,
                        merge_lock,
                        state_lock,
                        &ticket,
                        &mut ts,
                        &wt_path,
                        &wt_branch,
                        &mut merge_conflict_retries,
                    )? {
                        FinalizeOutcome::Merged
                        | FinalizeOutcome::Blocked
                        | FinalizeOutcome::Interrupted
                        | FinalizeOutcome::WaitingForBase => return Ok(()),
                        FinalizeOutcome::ConflictRequeued => {
                            // The dispatch that led here is not counted, and the rework the
                            // requeue forces is granted on top of the budget.
                            steps_used = steps_used.saturating_sub(1);
                            step_budget +=
                                index_at_start.saturating_sub(ts.state_machine.current_index);
                            continue;
                        }
                    }
                }
            }
            AgentSignal::Regress {
                reason,
                target_state,
                ..
            } => {
                let from_id = current_state.id.clone();
                let reason_clone = reason.clone();
                if step_kind != StepKind::HumanGate {
                    if let Some(run) = ts.runs.iter_mut().rev().find(|r| r.state_id == from_id) {
                        run.failed = true;
                    }
                }
                // Where the failure sends the ticket: an earlier state the agent named (already
                // checked against the transition policy), else this state's `on_fail`, else the
                // nearest earlier rework target.
                let named = Some(target_state.trim())
                    .filter(|t| !t.is_empty())
                    .and_then(|t| ts.state_machine.index_of(t).ok())
                    .filter(|idx| *idx < index_at_start);
                let Some(target_index) = named.or(failure_route) else {
                    if step_kind == StepKind::Agent {
                        // Nothing to go back to: dispatch the same step again with the reason.
                        ts.pending_resolution_note = Some(render_note(
                            workspace_root,
                            "notes/regress-first-step",
                            &PromptData::new()
                                .set("state.id", from_id.clone())
                                .set("reason", reason_clone.clone()),
                        ));
                        let mut event = info_event(
                            Some(&ticket.id),
                            "info",
                            format!(
                                "{} signalled regress from its first state '{from_id}'; dispatching the same state again: {reason_clone}",
                                ticket.id
                            ),
                        );
                        event.milestone_id = ticket.milestone_id.clone();
                        event.state = Some(from_id.clone());
                        event.model = Some(state_model.clone());
                        persist_ticket_update(
                            workspace_root,
                            dag_path,
                            state_lock,
                            &ts,
                            Some(event),
                        )?;
                        continue;
                    }
                    // A commands step or a human gate with nowhere to send the ticket.
                    let kind = if step_kind == StepKind::Commands {
                        "required_command_failed"
                    } else {
                        "blocked"
                    };
                    let reason = rec(
                        workspace_root,
                        "reason_no_failure_route",
                        &[
                            ("from_id", from_id.to_string()),
                            ("reason_clone", reason_clone.to_string()),
                        ],
                    );
                    ts.status = TicketStatus::Blocked;
                    ts.escalation = Some(EscalationRecord {
                        ticket_id: ticket.id.clone(),
                        kind: kind.into(),
                        target_planning_state: None,
                        reason: reason.clone(),
                        resolved: false,
                        resolution_note: None,
                    });
                    let mut event = info_event(Some(&ticket.id), "escalation", reason);
                    event.milestone_id = ticket.milestone_id.clone();
                    event.state = Some(from_id.clone());
                    event.tokens = Some(ts.context_tokens);
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                    return Ok(());
                };
                // A target further along is a repair step: its `advance` comes back here.
                if target_index > index_at_start {
                    ts.repair_return.insert(
                        ts.state_machine.states[target_index].id.clone(),
                        from_id.clone(),
                    );
                }
                let next_state_id = ts
                    .state_machine
                    .force_transition(target_index, reason_clone.clone())?
                    .id
                    .clone();
                // Deliver the root cause directly to the target state's next prompt
                let feedback = PromptData::new()
                    .set("from.id", from_id.clone())
                    .set("reason", reason_clone.clone());
                ts.pending_resolution_note = Some(match step_kind {
                    StepKind::Agent => {
                        render_note(workspace_root, "notes/regression-feedback", &feedback)
                    }
                    StepKind::Commands => {
                        render_note(workspace_root, "notes/check-failed", &feedback)
                    }
                    // The rejection text is already the note for the step it returns to.
                    StepKind::HumanGate => reason_clone.clone(),
                });
                // Rounds: how often this state has failed for the ticket.
                let rounds = if current_state.has_role(StateRole::Qa) {
                    ts.qa_rounds += 1;
                    ts.qa_rounds
                } else {
                    let counter = ts.fail_rounds.entry(current_state.id.clone()).or_insert(0);
                    *counter += 1;
                    *counter
                };
                // Model escalation: a review that says a test was weakened or the proof stubbed (T1)
                // asks a person to promote the state the ticket goes back to (approved, the
                // stronger model gets this round for free). A repeated gate failure is counted
                // here; the implementer's report of it (T3) is read when it advances.
                if ticket.assignee != Assignee::Human {
                    let target_state = ts.state_machine.states[target_index].clone();
                    let escalation_ctx = escalate::Ctx::new(
                        workspace_root,
                        dag_path,
                        config,
                        registry,
                        state_lock,
                        &ticket,
                    );
                    let failed_log = ts
                        .last_command_logs
                        .iter()
                        .rev()
                        .find(|l| !l.success)
                        .cloned();
                    if let (StepKind::Commands, Some(log)) = (step_kind, &failed_log) {
                        // Reaching this point means the base-broken check found the command
                        // healthy on a clean integration checkout.
                        escalate::note_gate_failure(&mut ts, &current_state.id, &log.command);
                    }
                    if step_kind == StepKind::Agent
                        && current_state.has_role(StateRole::Qa)
                        && escalate::consider(
                            &escalation_ctx,
                            &mut ts,
                            &target_state,
                            crate::escalation::Event::Rejected {
                                reason: &reason_clone,
                            },
                        )? == escalate::Outcome::Card
                    {
                        return Ok(());
                    }
                }
                if step_kind == StepKind::Agent && current_state.is_merge_gate() {
                    let mut review = BoardEntry::new(
                        ticket.id.clone(),
                        BoardKind::Review,
                        role_key,
                        rec(
                            workspace_root,
                            "review_changes_requested",
                            &[("summary", reason_clone.trim().to_string())],
                        ),
                    )
                    .model(state_model.clone())
                    .state(current_state.id.clone())
                    .meta("outcome", "changes_requested")
                    .meta("round", rounds)
                    .meta("changed_files", changed_files.clone());
                    if let Some(id) = attempt_id.as_deref() {
                        review = review.meta("attempt_id", id);
                    }
                    post_board(workspace_root, review);
                }
                persist_ticket_update(
                    workspace_root,
                    dag_path,
                    state_lock,
                    &ts,
                    Some(RunEvent {
                        config: None,
                        timestamp_epoch_secs: now_epoch_secs(),
                        ticket_id: Some(ticket.id.clone()),
                        milestone_id: ticket.milestone_id.clone(),
                        event_type: "state_transition".into(),
                        state: Some(next_state_id.clone()),
                        model: Some(state_model.clone()),
                        command: None,
                        exit_code: None,
                        tokens: Some(ts.context_tokens),
                        usage: None,
                        session: None,
                        agent: None,
                        estimated: false,
                        message: format!("Regressed {from_id} -> {next_state_id}: {reason_clone}"),
                    }),
                )?;

                // Round limit: the state keeps failing. Another round would repeat the same
                // failure, so the planner re-scopes the ticket, or a human takes over.
                let max_rounds = current_state.effective_max_rounds(runner_cfg.max_qa_rounds);
                if ticket.assignee != Assignee::Human && max_rounds > 0 && rounds >= max_rounds {
                    let reason = render_note(
                        workspace_root,
                        if current_state.has_role(StateRole::Qa) {
                            "reasons/rework-loop"
                        } else {
                            "reasons/rounds-exhausted"
                        },
                        &PromptData::new()
                            .set("ticket.id", ticket.id.clone())
                            .set("state.label", current_state.display_label())
                            .set("rounds", rounds.to_string())
                            .set("max_rounds", max_rounds.to_string())
                            .set("last_failure", reason_clone.clone()),
                    );
                    let (kind, target_planning_state) = match current_state.effective_on_exhausted()
                    {
                        OnExhausted::Planner => ("rework_loop", Some("decomposition".to_string())),
                        OnExhausted::Human => ("rounds_exhausted", None),
                    };
                    ts.status = TicketStatus::Blocked;
                    ts.escalation = Some(EscalationRecord {
                        ticket_id: ticket.id.clone(),
                        kind: kind.into(),
                        target_planning_state,
                        reason: reason.clone(),
                        resolved: false,
                        resolution_note: None,
                    });
                    let mut event = info_event(Some(&ticket.id), "escalation", reason);
                    event.milestone_id = ticket.milestone_id.clone();
                    event.state = Some(next_state_id);
                    event.model = Some(state_model.clone());
                    event.tokens = Some(ts.context_tokens);
                    persist_ticket_update(workspace_root, dag_path, state_lock, &ts, Some(event))?;
                    return Ok(());
                }

                // Anti-spiral bound: the same step failed as many times in a row as its round
                // limit (`[runner].max_qa_rounds` for a step without one). A person decides,
                // whatever the agent reports about the failure; the planner does not get it.
                let bound = if max_rounds > 0 {
                    max_rounds
                } else {
                    runner_cfg.max_qa_rounds
                } as usize;
                let streak = ts.failure_streak(&from_id).len();
                if ticket.assignee != Assignee::Human && bound > 0 && streak >= bound {
                    raise_spiral_card(
                        workspace_root,
                        dag_path,
                        state_lock,
                        &ticket,
                        &mut ts,
                        &current_state,
                    )?;
                    return Ok(());
                }
            }
        }
    }

    // Safety fallback if max steps hit without concluding
    ts.status = TicketStatus::Blocked;
    let reason = render_note(
        workspace_root,
        "reasons/step-cap",
        &PromptData::new().set("max_steps", runner_cfg.max_steps_per_ticket.to_string()),
    );
    ts.state_machine.clear_escalation();
    ts.escalation = Some(EscalationRecord {
        ticket_id: ticket.id.clone(),
        kind: "step_cap".into(),
        target_planning_state: Some("decomposition".into()),
        reason: reason.clone(),
        resolved: false,
        resolution_note: None,
    });
    persist_ticket_update(
        workspace_root,
        dag_path,
        state_lock,
        &ts,
        Some(RunEvent {
            config: None,
            timestamp_epoch_secs: now_epoch_secs(),
            ticket_id: Some(ticket.id.clone()),
            milestone_id: ticket.milestone_id.clone(),
            event_type: "escalation".into(),
            state: Some(ts.state_machine.current_state().id.clone()),
            model: Some(ts.resolved_model.clone()),
            command: None,
            exit_code: None,
            tokens: Some(ts.context_tokens),
            usage: None,
            session: None,
            agent: None,
            estimated: false,
            message: reason,
        }),
    )?;
    Ok(())
}

/// Escalation kind of a ticket stopped by the anti-spiral bound (never the planner's to answer).
pub const KIND_SPIRAL: &str = "spiral";

/// Stop a ticket whose `state` failed too many times in a row: blocked with a card for a person
/// that lists the failures (round, gate, exit code, log).
fn raise_spiral_card(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket: &Ticket,
    ts: &mut TicketRunState,
    state: &StateDefinition,
) -> Result<(), RunnerError> {
    let failures: Vec<crate::prompts::Row> = ts
        .failure_streak(&state.id)
        .into_iter()
        .map(|r| {
            crate::prompts::row([
                ("round", r.round.to_string()),
                (
                    "gate",
                    if r.command.is_empty() {
                        format!("{} ({})", r.model, r.result)
                    } else {
                        format!("`{}`", r.command)
                    },
                ),
                (
                    "exit_code",
                    r.exit_code.map(|c| c.to_string()).unwrap_or_default(),
                ),
                ("log", r.log.clone().unwrap_or_default()),
            ])
        })
        .collect();
    let reason = render_note(
        workspace_root,
        "reasons/spiral",
        &PromptData::new()
            .set("ticket.id", ticket.id.clone())
            .set("state.label", state.display_label())
            .set("count", failures.len().to_string())
            .rows("failures", failures),
    );
    ts.status = TicketStatus::Blocked;
    ts.escalation = Some(EscalationRecord {
        ticket_id: ticket.id.clone(),
        kind: KIND_SPIRAL.into(),
        target_planning_state: None,
        reason: reason.clone(),
        resolved: false,
        resolution_note: None,
    });
    let mut event = info_event(Some(&ticket.id), "escalation", reason);
    event.milestone_id = ticket.milestone_id.clone();
    event.state = Some(state.id.clone());
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))
}

/// Park a ticket at a human gate: it waits (without blocking the run) for
/// `prism ticket approve|reject`. The board entry says what is to be approved.
fn park_at_human_gate(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket: &Ticket,
    ts: &mut TicketRunState,
    gate: &StateDefinition,
    reject_route: Option<String>,
) -> Result<(), RunnerError> {
    let already_parked = ts.status == TicketStatus::AwaitingHuman
        && ts.awaiting_approval.as_deref() == Some(gate.id.as_str());
    ts.status = TicketStatus::AwaitingHuman;
    ts.awaiting_approval = Some(gate.id.clone());
    if already_parked {
        return persist_ticket_update(workspace_root, dag_path, state_lock, ts, None);
    }
    let body = render_note(
        workspace_root,
        "board/human-gate",
        &PromptData::new()
            .set("gate.label", gate.display_label())
            .set("ticket.id", ticket.id.clone())
            .set("ticket.title", ticket.title.clone())
            .opt("description", gate.description.as_deref().map(str::trim))
            .opt("worktree", ts.worktree_path.as_deref())
            .opt("work", ts.last_implement_summary.as_deref().map(str::trim))
            .opt("reject_route", reject_route.as_deref()),
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket.id.clone(),
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            body,
        )
        .state(gate.id.clone())
        .meta("outcome", "awaiting_approval")
        .meta("gate", gate.id.clone())
        .meta("gate_label", gate.display_label()),
    );
    let mut event = info_event(
        Some(&ticket.id),
        "info",
        format!(
            "{} waits for a human to approve '{}' (`prism ticket approve {}` / `prism ticket reject {} --note ...`).",
            ticket.id,
            gate.display_label(),
            ticket.id,
            ticket.id
        ),
    );
    event.milestone_id = ticket.milestone_id.clone();
    event.state = Some(gate.id.clone());
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))
}

/// A ticket whose agent pair is out of usage with no usable fallback. Returns `Ok(true)` when the
/// worker should stop (the ticket now waits, or was blocked because the wait already exceeded
/// `[runner].max_usage_wait_secs`), `Ok(false)` when the pair is available again after all.
fn park_ticket_for_usage(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ts: &mut TicketRunState,
    waiting_on: &AgentPair,
) -> Result<bool, RunnerError> {
    let wait = {
        let guard = lock_state(state_lock);
        find_usage_wait(config, &guard.0, waiting_on).cloned()
    };
    let Some(wait) = wait else {
        return Ok(false);
    };
    if wait.gave_up {
        let reason = usage_give_up_reason(
            workspace_root,
            &wait,
            config.runner_config().max_usage_wait_secs,
        );
        ts.status = TicketStatus::Blocked;
        ts.waiting_for_usage = None;
        ts.escalation = Some(EscalationRecord {
            ticket_id: ts.ticket_id.clone(),
            kind: "harness_unavailable".into(),
            target_planning_state: None,
            reason: reason.clone(),
            resolved: false,
            resolution_note: None,
        });
        let mut event = info_event(Some(&ts.ticket_id), "error", reason);
        event.state = Some(ts.state_machine.current_state().id.clone());
        event.model = Some(wait.pair.model.clone());
        event.agent = Some(AgentUse::new(&wait.pair, false));
        persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))?;
        clear_ticket_waiting(&mut lock_state(state_lock).0, &ts.ticket_id);
        return Ok(true);
    }
    // Persist the ticket first, then put the waiting marker on the shared copy and mirror it.
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, None)?;
    let mut guard = lock_state(state_lock);
    let (ref mut rs, _) = *guard;
    note_ticket_waiting(workspace_root, config, rs, &ts.ticket_id, waiting_on)?;
    ts.waiting_for_usage = rs
        .tickets
        .get(&ts.ticket_id)
        .and_then(|t| t.waiting_for_usage.clone());
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs)?;
    Ok(true)
}

/// Apply a human's decision on a ticket parked at a human gate, in memory. The runner acts on it
/// when the ticket is next scheduled: approve advances it, reject routes it per `on_fail` with
/// the note.
fn apply_gate_decision(
    workspace_root: &Path,
    state: &mut RunState,
    dag: &mut TicketDag,
    ticket_id: &str,
    approved: bool,
    note: &str,
) -> Result<(), RunnerError> {
    let note = note.trim();
    let ts = state
        .tickets
        .get_mut(ticket_id)
        .ok_or_else(|| RunnerError::UnknownTicket(ticket_id.to_string()))?;
    let gate = ts.state_machine.current_state().clone();
    if ts.status != TicketStatus::AwaitingHuman
        || gate.step_kind() != StepKind::HumanGate
        || ts.awaiting_approval.as_deref() != Some(gate.id.as_str())
    {
        return Err(RunnerError::TicketAction(format!(
            "ticket {ticket_id} is not waiting for approval (status {}, state '{}'); there is nothing to {}",
            ts.status.as_str(),
            gate.id,
            if approved { "approve" } else { "reject" }
        )));
    }
    if !approved && note.is_empty() {
        return Err(RunnerError::TicketAction(
            "a rejection needs a note saying what to change".into(),
        ));
    }
    ts.gate_decision = Some(GateDecision {
        state_id: gate.id.clone(),
        approved,
        note: note.to_string(),
    });
    ts.awaiting_approval = None;
    ts.status = TicketStatus::InProgress;
    if let Some(ticket) = dag.tickets.iter_mut().find(|t| t.id == ticket_id) {
        ticket.status = TicketStatus::InProgress;
    }
    let verdict = if approved { "approved" } else { "rejected" };
    let body = if note.is_empty() {
        rec(
            workspace_root,
            "gate_decision",
            &[
                (
                    "verdict",
                    rec(workspace_root, &format!("verdict.{verdict}"), &[]),
                ),
                ("gate_label", gate.display_label().to_string()),
            ],
        )
    } else {
        rec(
            workspace_root,
            "gate_decision_note",
            &[
                (
                    "verdict",
                    rec(workspace_root, &format!("verdict.{verdict}"), &[]),
                ),
                ("gate_label", gate.display_label().to_string()),
                ("note", note.to_string()),
            ],
        )
    };
    post_board(
        workspace_root,
        BoardEntry::new(ticket_id, BoardKind::Decision, "human", body.clone())
            .state(gate.id.clone())
            .meta("outcome", verdict)
            .meta("gate", gate.id.clone()),
    );
    if state.status == RunStatus::Blocked {
        state.status = RunStatus::Paused;
    }
    state.updated_at_epoch_secs = now_epoch_secs();
    let mut event = info_event(Some(ticket_id), "info", format!("{ticket_id}: {body}"));
    event.state = Some(gate.id);
    record_event(workspace_root, state, event)
}

/// Approve (`approved = true`) or reject a ticket parked at a human gate
/// (`prism ticket approve|reject`). A rejection needs a note. Returns `Ok(true)` when applied
/// now; while a run is active the request is queued in the inbox (`Ok(false)`). The ticket moves
/// on when it is next scheduled (`prism run` when no run is active).
pub fn decide_ticket_gate(
    workspace_root: &Path,
    ticket_id: &str,
    approved: bool,
    note: &str,
) -> Result<bool, RunnerError> {
    if active_run_pid(workspace_root).is_some() {
        append_inbox_request(
            workspace_root,
            &ControlRequest::GateDecision {
                ticket_id: ticket_id.to_string(),
                approved,
                note: note.trim().to_string(),
            },
        )?;
        return Ok(false);
    }
    let (_config, dag_path, mut dag, mut state) = load_for_ticket_command(workspace_root)?;
    apply_gate_decision(
        workspace_root,
        &mut state,
        &mut dag,
        ticket_id,
        approved,
        note,
    )?;
    dag.save_to_file(&dag_path)?;
    save_run_state(workspace_root, &state)?;
    Ok(true)
}

const MAX_MERGE_CONFLICT_RETRIES: u32 = 3;

enum FinalizeOutcome {
    Merged,
    /// Regressed to the implement state (merge conflict or merge-gate failure) for automatic rework.
    ConflictRequeued,
    Blocked,
    /// PRISM is shutting down; nothing was decided and the ticket stays in progress.
    Interrupted,
    /// The gate failed on the integration branch itself: the ticket waits for it to be fixed.
    WaitingForBase,
}

enum MergeAttemptResult {
    Merged,
    Interrupted,
    ConflictInWorktree {
        integration_branch: String,
        conflicted_files: Vec<String>,
    },
    GateFailed {
        integration_branch: String,
    },
    Failed(String),
}

#[allow(clippy::too_many_arguments)]
fn finalize_verified_slice<C>(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    worktree_mgr: &WorktreeManager,
    command_runner: &C,
    merge_lock: &Mutex<()>,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket: &Ticket,
    ts: &mut TicketRunState,
    wt_path: &Path,
    wt_branch: &str,
    merge_conflict_retries: &mut u32,
) -> Result<FinalizeOutcome, RunnerError>
where
    C: CommandRunner + Sync,
{
    let can_auto_resolve = *merge_conflict_retries < MAX_MERGE_CONFLICT_RETRIES
        && (ts
            .state_machine
            .states
            .iter()
            .any(|s| s.is_rework_target() && !s.is_milestone_scope())
            || ts.state_machine.current_index > 0);
    let ticket_scope = load_scope(workspace_root, ticket.scope.as_deref());
    // A scoped ticket's merge gate is its scope's milestone check, when it has one.
    let gate_commands = match ticket_scope.as_ref() {
        Some(scope) if !scope.checks.milestone.is_empty() => scope.checks.milestone.clone(),
        _ => merge_gate_commands(config),
    };
    let (has_setup_commands, ui_app, conventions) = {
        let guard = lock_state(state_lock);
        (
            !guard.1.setup_commands.is_empty(),
            guard.1.resolved_domain_profile() == "ui_ux_app",
            guard.1.conventions.clone(),
        )
    };
    let mut gate_logs: Vec<CommandExecutionLog> = Vec::new();
    // Files this slice changes relative to the integration branch (for the merge handoff).
    let mut merged_files: Vec<String> = Vec::new();

    let merge_result: MergeAttemptResult = 'merge: {
        let _git_guard = lock_state(merge_lock);
        let root_nm = workspace_root.join("node_modules");
        let wt_nm = wt_path.join("node_modules");

        // Remove symlinked node_modules before staging, or hoist newly installed node_modules
        // into workspace_root so subsequent worktrees inherit dependencies without re-installing.
        if let Ok(meta) = std::fs::symlink_metadata(&wt_nm) {
            if meta.file_type().is_symlink() {
                let _ = std::fs::remove_file(&wt_nm);
            } else if meta.is_dir() && !root_nm.exists() && !has_setup_commands {
                // Legacy sharing for plans without `setup_commands`: a slice's own install is
                // hoisted so later worktrees can link to it. With setup commands every checkout
                // installs for itself and nothing is moved or linked.
                let _ = std::fs::rename(&wt_nm, &root_nm);
            }
        }

        // If agent wrote files in the worktree without committing (or resolved a merge without committing),
        // commit them on the slice branch.
        commit_worktree_changes(
            wt_path,
            &format!("feat({}): {}", ticket.id, ticket.title),
            ticket_scope.as_ref(),
        )?;

        // 1. Bring the current integration branch into the slice so the gate below tests exactly
        //    what the integration branch will contain after this merge.
        let integration_branch =
            detect_git_branch(workspace_root).unwrap_or_else(|_| "master".into());
        let head_before_merge = run_git_in(wt_path, &["rev-parse", "HEAD"])
            .map(|sha| sha.trim().to_string())
            .unwrap_or_else(|_| "HEAD".to_string());
        if let Err(err) = run_git_in(wt_path, &["merge", "--no-edit", &integration_branch]) {
            let conflicted_files: Vec<String> =
                run_git_in(wt_path, &["diff", "--name-only", "--diff-filter=U"])
                    .unwrap_or_default()
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
            if conflicted_files.is_empty() || !can_auto_resolve {
                let _ = run_git_in(wt_path, &["merge", "--abort"]);
                break 'merge MergeAttemptResult::Failed(err.to_string());
            }
            // Restore node_modules symlink inside wt_path so the agent can
            // run typecheck/test/build while resolving conflicts.
            #[cfg(unix)]
            {
                if !has_setup_commands && root_nm.is_dir() && !wt_nm.exists() {
                    let _ = std::os::unix::fs::symlink(&root_nm, &wt_nm);
                }
            }
            break 'merge MergeAttemptResult::ConflictInWorktree {
                integration_branch,
                conflicted_files,
            };
        }

        // 1b. The merge may have brought in new dependencies (a lock or manifest file changed):
        //     what the worktree installed at its start is stale, so the plan's setup commands run
        //     again before the gate builds anything.
        let manifests_changed = changed_dependency_files(
            run_git_in(
                wt_path,
                &["diff", "--name-only", &head_before_merge, "HEAD"],
            )
            .unwrap_or_default()
            .lines(),
        );
        let setup_commands_now = {
            let guard = lock_state(state_lock);
            if ticket.kind == crate::dag::TicketKind::Skeleton && guard.1.scaffold.is_none() {
                Vec::new()
            } else {
                guard.1.setup_commands.clone()
            }
        };
        let setup_commands_now = with_scope_setup(setup_commands_now, ticket_scope.as_ref());
        // Setup commands registered by another ticket since this worktree ran its setup.
        let setup_stale = setup_marker_is_stale(wt_path, &setup_commands_now);
        if !manifests_changed.is_empty() || setup_stale {
            let setup_commands = setup_commands_now;
            if !setup_commands.is_empty() {
                if !manifests_changed.is_empty() {
                    let _ = std::fs::remove_file(wt_path.join(SETUP_MARKER_REL));
                }
                let message = if manifests_changed.is_empty() {
                    format!(
                        "Merging `{integration_branch}` into {} brought new setup commands; running the setup commands again in the worktree before the merge gate.",
                        ticket.id
                    )
                } else {
                    format!(
                        "Merging `{integration_branch}` into {} changed {}; running the setup commands again in the worktree before the merge gate.",
                        ticket.id,
                        manifests_changed.join(", ")
                    )
                };
                {
                    let mut guard = lock_state(state_lock);
                    record_event(
                        workspace_root,
                        &mut guard.0,
                        info_event(Some(&ticket.id), "setup_rerun", message),
                    )?;
                }
                let rerun_tracker = CommandTracker {
                    workspace_root,
                    state_lock,
                    subject: ticket.id.clone(),
                    label: "setup re-run",
                };
                match run_setup_commands(
                    command_runner,
                    &setup_commands,
                    wt_path,
                    Some(&rerun_tracker),
                ) {
                    Ok(_) => {}
                    Err(failed) => {
                        if shutdown_requested() {
                            break 'merge MergeAttemptResult::Interrupted;
                        }
                        gate_logs.push(failed);
                        break 'merge MergeAttemptResult::GateFailed { integration_branch };
                    }
                }
            }
        }

        // 1c. Gate lint: the end-to-end tests must drive the real app, not a fake of it. That is
        //     an app-only gate: a flow that does not declare app gates skips it. A pack's own
        //     lint forbids inline suppressions in the files the ticket owns.
        let touched = files_touched_since(wt_path, &integration_branch);
        if config.state_machines.has_app_gates(ticket.flow.as_deref()) {
            if let Some(log) = e2e_lint_log(
                workspace_root,
                config,
                &conventions,
                ui_app,
                &ticket.id,
                wt_path,
                touched.as_deref(),
            ) {
                gate_logs.push(log);
                break 'merge MergeAttemptResult::GateFailed { integration_branch };
            }
        }
        if let Some(log) = pack_gate_lint_log(workspace_root, wt_path, ticket, touched.as_deref()) {
            gate_logs.push(log);
            break 'merge MergeAttemptResult::GateFailed { integration_branch };
        }

        // 1d. Scope boundary first (the diff stays inside the scope's `change` paths), then the
        //     write boundary: the diff stays inside the ticket's owned paths.
        if let Some(log) =
            scope_boundary_log(workspace_root, ticket_scope.as_ref(), touched.as_deref())
        {
            gate_logs.push(log);
            break 'merge MergeAttemptResult::GateFailed { integration_branch };
        }
        if let Some(log) = write_boundary_log(workspace_root, config, ticket, touched.as_deref()) {
            gate_logs.push(log);
            break 'merge MergeAttemptResult::GateFailed { integration_branch };
        }

        // 2. Deterministic merge gate: PRISM itself runs the gate on the would-be integration result.
        //    A slice whose QA agent claimed "passes" but breaks the integrated suite never merges.
        if !gate_commands.is_empty() {
            #[cfg(unix)]
            {
                if !has_setup_commands && root_nm.is_dir() && !wt_nm.exists() {
                    let _ = std::os::unix::fs::symlink(&root_nm, &wt_nm);
                }
            }
            let mut failed = false;
            for cmd in &gate_commands {
                let log = CommandTracker {
                    workspace_root,
                    state_lock,
                    subject: ticket.id.clone(),
                    label: "merge gate",
                }
                .run(
                    command_runner,
                    &expand_scope_placeholders(workspace_root, wt_path, ticket_scope.as_ref(), cmd),
                    wt_path,
                );
                let ok = log.success;
                gate_logs.push(log);
                if !ok {
                    failed = true;
                    break;
                }
            }
            if let Ok(meta) = std::fs::symlink_metadata(&wt_nm) {
                if meta.file_type().is_symlink() {
                    let _ = std::fs::remove_file(&wt_nm);
                }
            }
            // A gate command killed by PRISM's own shutdown is not a gate failure.
            if shutdown_requested() {
                break 'merge MergeAttemptResult::Interrupted;
            }
            if failed {
                break 'merge MergeAttemptResult::GateFailed { integration_branch };
            }
        }

        merged_files = filter_changed_files(
            run_git_in(
                wt_path,
                &[
                    "diff",
                    "--name-only",
                    &format!("{integration_branch}...HEAD"),
                ],
            )
            .unwrap_or_default()
            .lines()
            .map(str::to_string),
        );

        // 3. Merge the gated slice into the integration branch.
        let merge_msg = format!("Merge {} ({})", wt_branch, ticket.id);
        match run_git_in(
            workspace_root,
            &["merge", "--no-ff", "--no-edit", "-m", &merge_msg, wt_branch],
        ) {
            Ok(_) => {
                // Verified: keep a small residue of its scratch folder (logs first), then the
                // worktree goes and the scratch folder with it.
                crate::scratch::finish_dir(
                    workspace_root,
                    &wt_path.join(crate::scratch::WORKTREE_SCRATCH_REL_DIR),
                    &crate::scratch::folder_name(&ticket.id),
                    config.runner_config().scratch_keep_bytes,
                    false,
                );
                let _ = worktree_mgr.clean(&ticket.id)?;
                MergeAttemptResult::Merged
            }
            Err(err) => {
                // Always abort failed merge so workspace_root is never left in MERGING state
                let _ = run_git_in(workspace_root, &["merge", "--abort"]);
                MergeAttemptResult::Failed(err.to_string())
            }
        }
    };

    if matches!(merge_result, MergeAttemptResult::Interrupted) {
        persist_ticket_update(workspace_root, dag_path, state_lock, ts, None)?;
        return Ok(FinalizeOutcome::Interrupted);
    }

    // Record every gate command outcome for the Engineering Drawer / audit trail.
    for log in &gate_logs {
        post_gate(
            workspace_root,
            &ticket.id,
            "merge_gate",
            "merge gate",
            log,
            log.success,
            if log.success { "passed" } else { "failed" },
        );
        persist_ticket_update(
            workspace_root,
            dag_path,
            state_lock,
            ts,
            Some(RunEvent {
                config: None,
                timestamp_epoch_secs: now_epoch_secs(),
                ticket_id: Some(ticket.id.clone()),
                milestone_id: ticket.milestone_id.clone(),
                event_type: "command_exit".into(),
                state: Some("merge_gate".into()),
                model: None,
                command: Some(log.command.clone()),
                exit_code: log.exit_code,
                tokens: Some(ts.context_tokens),
                usage: None,
                session: None,
                agent: None,
                estimated: false,
                message: if log.success {
                    format!("merge gate `{}` passed (exit 0)", log.command)
                } else {
                    format!(
                        "merge gate `{}` failed ({}): {}",
                        log.command,
                        log_exit_text(workspace_root, log),
                        command_output_note(workspace_root, log)
                    )
                },
            }),
        )?;
    }

    match merge_result {
        MergeAttemptResult::ConflictInWorktree {
            integration_branch,
            conflicted_files,
        } => {
            *merge_conflict_retries += 1;
            let files_list = conflicted_files.join(", ");
            let target_state = implement_state_id(&ts.state_machine);
            post_board(
                workspace_root,
                BoardEntry::new(
                    ticket.id.clone(),
                    BoardKind::Gate,
                    ORCHESTRATOR_ROLE,
                    rec(
                        workspace_root,
                        "merge_conflict",
                        &[
                            ("integration_branch", integration_branch.to_string()),
                            ("files_list", files_list.to_string()),
                            ("attempt", merge_conflict_retries.to_string()),
                            ("max_retries", MAX_MERGE_CONFLICT_RETRIES.to_string()),
                            ("target_state", target_state.to_string()),
                        ],
                    ),
                )
                .state("merge")
                .meta("outcome", "merge_conflict")
                .meta("conflicted_files", conflicted_files.clone()),
            );
            let regress_reason = rec(
                workspace_root,
                "merge_conflict_regress_reason",
                &[
                    ("integration_branch", integration_branch.to_string()),
                    ("files_list", files_list.to_string()),
                    ("attempt", merge_conflict_retries.to_string()),
                    ("max_retries", MAX_MERGE_CONFLICT_RETRIES.to_string()),
                ],
            );
            if ts
                .state_machine
                .apply_signal(AgentSignal::Regress {
                    target_state: target_state.clone(),
                    reason: regress_reason.clone(),
                    notes: None,
                    scope: None,
                })
                .is_err()
            {
                if let Ok(idx) = ts.state_machine.index_of(&target_state) {
                    ts.state_machine.current_index = idx;
                }
            }
            ts.status = TicketStatus::InProgress;
            ts.conflict_rework = true;
            ts.pending_resolution_note = Some(render_note(
                workspace_root,
                "notes/merge-conflict",
                &PromptData::new()
                    .set("attempt", merge_conflict_retries.to_string())
                    .set("max_attempts", MAX_MERGE_CONFLICT_RETRIES.to_string())
                    .set("integration_branch", integration_branch.clone())
                    .set("files", files_list.clone()),
            ));
            persist_ticket_update(
                workspace_root,
                dag_path,
                state_lock,
                ts,
                Some(RunEvent {
                    config: None,
                    timestamp_epoch_secs: now_epoch_secs(),
                    ticket_id: Some(ticket.id.clone()),
                    milestone_id: ticket.milestone_id.clone(),
                    event_type: "state_transition".into(),
                    state: Some(target_state.clone()),
                    model: Some(ts.resolved_model.clone()),
                    command: Some(format!("git merge --no-edit {integration_branch}")),
                    exit_code: Some(1),
                    tokens: Some(ts.context_tokens),
                    usage: None,
                    session: None,
                    agent: None,
                    estimated: false,
                    message: rec(
                        workspace_root,
                        "merge_conflict_event",
                        &[
                            ("integration_branch", integration_branch.to_string()),
                            ("files_list", files_list.to_string()),
                            ("ticket_id", ticket.id.to_string()),
                            ("target_state", target_state.to_string()),
                            ("attempt", merge_conflict_retries.to_string()),
                            ("max_retries", MAX_MERGE_CONFLICT_RETRIES.to_string()),
                        ],
                    ),
                }),
            )?;
            return Ok(FinalizeOutcome::ConflictRequeued);
        }
        MergeAttemptResult::Failed(merge_err) => {
            let reason = rec(
                workspace_root,
                "reason_merge_failed",
                &[
                    ("wt_branch", wt_branch.to_string()),
                    ("merge_err", merge_err.to_string()),
                ],
            );
            ts.status = TicketStatus::Blocked;
            ts.escalation = Some(EscalationRecord {
                ticket_id: ticket.id.clone(),
                kind: "blocked".into(),
                target_planning_state: None,
                reason: reason.clone(),
                resolved: false,
                resolution_note: None,
            });
            persist_ticket_update(
                workspace_root,
                dag_path,
                state_lock,
                ts,
                Some(RunEvent {
                    config: None,
                    timestamp_epoch_secs: now_epoch_secs(),
                    ticket_id: Some(ticket.id.clone()),
                    milestone_id: ticket.milestone_id.clone(),
                    event_type: "error".into(),
                    state: Some(ts.state_machine.current_state().id.clone()),
                    model: Some(ts.resolved_model.clone()),
                    command: Some(format!("git merge --no-ff {wt_branch}")),
                    exit_code: Some(1),
                    tokens: Some(ts.context_tokens),
                    usage: None,
                    session: None,
                    agent: None,
                    estimated: false,
                    message: reason,
                }),
            )?;
            return Ok(FinalizeOutcome::Blocked);
        }
        MergeAttemptResult::GateFailed { integration_branch } => {
            // The same gate command failing on the integration branch is not this slice's fault:
            // no failure is counted and the ticket waits for the branch to be fixed.
            if let Some(failing) = gate_logs
                .iter()
                .find(|l| {
                    !l.success
                        && l.command != E2E_LINT_COMMAND
                        && l.command != WRITE_BOUNDARY_COMMAND
                })
                .cloned()
            {
                if base::park_if_base_broken(
                    workspace_root,
                    dag_path,
                    worktree_mgr,
                    command_runner,
                    state_lock,
                    ts,
                    &gate_commands,
                    &failing,
                )? {
                    return Ok(FinalizeOutcome::WaitingForBase);
                }
            }
            ts.merge_gate_failures += 1;
            let failed = gate_logs.iter().find(|l| !l.success).cloned();
            let failed_cmd = failed
                .as_ref()
                .map(|l| l.command.clone())
                .unwrap_or_default();
            let output_tail = failed
                .as_ref()
                .map(|l| command_output_note(workspace_root, l))
                .unwrap_or_default();
            let reason = render_note(
                workspace_root,
                "reasons/merge-gate-failed",
                &PromptData::new()
                    .set("command", failed_cmd.clone())
                    .set("integration_branch", integration_branch.clone())
                    .set("failures", ts.merge_gate_failures.to_string())
                    .set("max_failures", MAX_MERGE_GATE_FAILURES.to_string()),
            );
            if ts.merge_gate_failures >= MAX_MERGE_GATE_FAILURES {
                ts.status = TicketStatus::Blocked;
                ts.escalation = Some(EscalationRecord {
                    ticket_id: ticket.id.clone(),
                    kind: "merge_gate_failed".into(),
                    target_planning_state: Some("decomposition".into()),
                    reason: format!("{reason}\n{output_tail}"),
                    resolved: false,
                    resolution_note: None,
                });
                persist_ticket_update(
                    workspace_root,
                    dag_path,
                    state_lock,
                    ts,
                    Some(RunEvent {
                        config: None,
                        timestamp_epoch_secs: now_epoch_secs(),
                        ticket_id: Some(ticket.id.clone()),
                        milestone_id: ticket.milestone_id.clone(),
                        event_type: "escalation".into(),
                        state: Some(ts.state_machine.current_state().id.clone()),
                        model: Some(ts.resolved_model.clone()),
                        command: Some(failed_cmd),
                        exit_code: failed.as_ref().and_then(|l| l.exit_code),
                        tokens: Some(ts.context_tokens),
                        usage: None,
                        session: None,
                        agent: None,
                        estimated: false,
                        message: reason,
                    }),
                )?;
                return Ok(FinalizeOutcome::Blocked);
            }
            let target_state = implement_state_id(&ts.state_machine);
            if ts
                .state_machine
                .apply_signal(AgentSignal::Regress {
                    target_state: target_state.clone(),
                    reason: reason.clone(),
                    notes: None,
                    scope: None,
                })
                .is_err()
            {
                if let Ok(idx) = ts.state_machine.index_of(&target_state) {
                    ts.state_machine.current_index = idx;
                }
            }
            ts.status = TicketStatus::InProgress;
            ts.pending_resolution_note = Some(render_note(
                workspace_root,
                "notes/merge-gate-failure",
                &PromptData::new()
                    .set("failures", ts.merge_gate_failures.to_string())
                    .set("max_failures", MAX_MERGE_GATE_FAILURES.to_string())
                    .set("integration_branch", integration_branch.clone())
                    .set("command", failed_cmd.clone())
                    .set("output", output_tail.clone()),
            ));
            persist_ticket_update(
                workspace_root,
                dag_path,
                state_lock,
                ts,
                Some(RunEvent {
                    config: None,
                    timestamp_epoch_secs: now_epoch_secs(),
                    ticket_id: Some(ticket.id.clone()),
                    milestone_id: ticket.milestone_id.clone(),
                    event_type: "state_transition".into(),
                    state: Some(target_state.clone()),
                    model: Some(ts.resolved_model.clone()),
                    command: Some(failed_cmd),
                    exit_code: failed.as_ref().and_then(|l| l.exit_code),
                    tokens: Some(ts.context_tokens),
                    usage: None,
                    session: None,
                    agent: None,
                    estimated: false,
                    message: format!("Regressed {} -> {target_state}: {reason}", ticket.id),
                }),
            )?;
            return Ok(FinalizeOutcome::ConflictRequeued);
        }
        MergeAttemptResult::Merged | MergeAttemptResult::Interrupted => {}
    }

    ts.status = TicketStatus::Verified;
    ts.worktree_path = None;
    adopt_registered_setup_commands(workspace_root, state_lock, ticket, ts);
    // Handoff: what dependent tickets need to know about this one, without reading its code.
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket.id.clone(),
            BoardKind::Handoff,
            ts.state_machine.states[rework_index(&ts.state_machine)].role_key(),
            ts.last_implement_summary
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    rec(
                        workspace_root,
                        "handoff_no_summary",
                        &[("ticket_title", ticket.title.to_string())],
                    )
                }),
        )
        .model(ts.resolved_model.clone())
        .meta("outcome", "merged")
        .meta("title", ticket.title.clone())
        .meta("changed_files", merged_files),
    );
    persist_ticket_update(
        workspace_root,
        dag_path,
        state_lock,
        ts,
        Some(RunEvent {
            config: None,
            timestamp_epoch_secs: now_epoch_secs(),
            ticket_id: Some(ticket.id.clone()),
            milestone_id: ticket.milestone_id.clone(),
            event_type: "merge".into(),
            state: Some(ts.state_machine.current_state().id.clone()),
            model: Some(ts.resolved_model.clone()),
            command: Some(format!("git merge --no-ff {wt_branch} && prism worktree clean {}", ticket.id)),
            exit_code: Some(0),
            tokens: Some(ts.context_tokens),
            usage: None,
            session: None,
            agent: None,
            estimated: false,
            message: format!(
                "Merged {wt_branch} into integration branch, cleaned worktree, and marked {} Verified.",
                ticket.id
            ),
        }),
    )?;
    Ok(FinalizeOutcome::Merged)
}

/// Usage for one completed dispatch: what the harness reported, else a marked length estimate.
fn dispatch_usage(output: &HarnessOutput, prompt: &str) -> TokenUsage {
    match &output.usage {
        Some(reported) => TokenUsage {
            dispatches: 1,
            estimated: false,
            ..reported.clone()
        },
        None => TokenUsage::estimate(prompt, &output.stdout),
    }
}

/// Add one dispatch's usage to the per-model, per-role and per-harness totals, and to the
/// fallback total when it ran on a fallback pair.
/// `usage` with a cost, when the run has a spending cap: a harness that reports none is priced from the cached price table and the tokens it used, so
/// the cap sees what the dispatch cost. A local pair costs nothing; an unpriced model stays 0.
fn priced_usage(
    workspace_root: &Path,
    config: &PrismConfig,
    rs: &RunState,
    agent: &AgentUse,
    usage: &TokenUsage,
) -> TokenUsage {
    let mut usage = usage.clone();
    let pair = AgentPair::new(agent.harness.clone(), agent.model.clone());
    if usage.cost_micro_usd > 0
        || usage.total_tokens() == 0
        || spend_cap_micro(config, rs).is_none()
        || config.is_local_pair(&pair)
    {
        return usage;
    }
    let book = crate::pricing::PriceBook::load(
        workspace_root,
        config,
        crate::pricing::Refresh::CacheOnly,
        &crate::pricing::Env::for_user(),
    );
    if let Some(found) = book.lookup(&pair.harness, &pair.model) {
        let p = &found.price;
        // Prices are USD per million tokens, so price x tokens is micro-dollars.
        let micro = p.input * usage.input_tokens as f64
            + p.output * usage.output_tokens as f64
            + p.cache_read * usage.cache_read_input_tokens as f64
            + p.cache_write * usage.cache_creation_input_tokens as f64;
        usage.cost_micro_usd = micro.round().max(0.0) as u64;
    }
    usage
}

/// Whether a dispatch to `pair` cannot be held to the run's spending cap: the run has a cap, the
/// pair is a cloud one, an earlier dispatch to its model reported no cost, and the price table has
/// no price for it, so its cost cannot even be estimated. The first dispatch is how PRISM learns
/// whether a harness reports cost.
fn cost_cannot_be_counted(
    workspace_root: &Path,
    config: &PrismConfig,
    rs: &RunState,
    pair: &AgentPair,
) -> bool {
    let seen_without_cost = rs
        .usage_by_model
        .get(&pair.model)
        .is_some_and(|u| u.dispatches > 0 && u.cost_micro_usd == 0);
    seen_without_cost
        && spend_cap_micro(config, rs).is_some()
        && !config.is_local_pair(pair)
        && crate::pricing::PriceBook::load(
            workspace_root,
            config,
            crate::pricing::Refresh::CacheOnly,
            &crate::pricing::Env::for_user(),
        )
        .lookup(&pair.harness, &pair.model)
        .is_none()
}

/// [`accumulate_usage`] after [`priced_usage`]: what a dispatch of this run adds to the totals.
fn accumulate_priced_usage(
    workspace_root: &Path,
    config: &PrismConfig,
    rs: &mut RunState,
    agent: &AgentUse,
    role_key: &str,
    usage: &TokenUsage,
) {
    let priced = priced_usage(workspace_root, config, rs, agent, usage);
    accumulate_usage(rs, agent, role_key, &priced);
}

fn accumulate_usage(rs: &mut RunState, agent: &AgentUse, role_key: &str, usage: &TokenUsage) {
    rs.usage_by_model
        .entry(agent.model.clone())
        .or_default()
        .accumulate(usage);
    rs.usage_by_role
        .entry(role_key.to_string())
        .or_default()
        .accumulate(usage);
    if !agent.harness.trim().is_empty() {
        rs.usage_by_harness
            .entry(agent.harness.clone())
            .or_default()
            .accumulate(usage);
    }
    if agent.fallback {
        rs.usage_on_fallback.accumulate(usage);
    }
}

/// Record the token usage of one planner call made outside a run (project plan generation):
/// summed per model and under role `planner`, plus a `usage` event, so `prism usage` shows it.
pub fn record_planner_usage(
    workspace_root: &Path,
    state: &mut RunState,
    model: &str,
    subject: &str,
    usage: &TokenUsage,
) -> Result<(), RunnerError> {
    record_planner_usage_on(workspace_root, state, None, model, subject, usage)
}

/// [`record_planner_usage`] that also names the harness the planner ran on.
pub fn record_planner_usage_on(
    workspace_root: &Path,
    state: &mut RunState,
    harness: Option<&str>,
    model: &str,
    subject: &str,
    usage: &TokenUsage,
) -> Result<(), RunnerError> {
    let agent = AgentUse {
        harness: harness.map(str::to_string).unwrap_or_default(),
        model: model.to_string(),
        fallback: false,
    };
    accumulate_usage(state, &agent, PLANNER_ROLE, usage);
    state.updated_at_epoch_secs = now_epoch_secs();
    record_event(
        workspace_root,
        state,
        RunEvent {
            config: None,
            timestamp_epoch_secs: now_epoch_secs(),
            ticket_id: None,
            milestone_id: None,
            event_type: "usage".into(),
            state: Some(PLANNER_ROLE.to_string()),
            model: Some(model.to_string()),
            command: None,
            exit_code: None,
            tokens: Some(usage.total_tokens() as usize),
            usage: Some(usage.clone()),
            estimated: usage.estimated,
            session: None,
            agent: Some(agent).filter(|a| !a.harness.is_empty()),
            message: usage_message(subject, PLANNER_ROLE, model, usage),
        },
    )
}

/// The configuration fingerprint of the dispatch that just ran on this thread (the prompt and
/// agent files it read, see [`crate::prompts::begin_read_log`]). Records a `run_config` event with
/// the full per-file map when this is the first dispatch of the run or the fingerprint differs
/// from the last one (prompts are reloaded on every dispatch, so an edit mid-run shows up here).
fn dispatch_config(
    workspace_root: &Path,
    config: &PrismConfig,
    rs: &mut RunState,
    harness: &str,
    model: &str,
) -> Result<crate::fingerprint::ConfigRecord, RunnerError> {
    let mut files = crate::prompts::read_log();
    // The scaffold the project was generated from shapes every dispatch like a prompt file does.
    if let Some(record) = crate::scaffold::read_record(workspace_root) {
        files.push(crate::fingerprint::PromptFileHash {
            path: format!("{}/{}", crate::scaffold::SCAFFOLDS_REL_DIR, record.id),
            hash: record.hash,
            status: "scaffold".into(),
        });
    }
    let full = crate::fingerprint::compute(config, harness, model, files);
    let unseen = !rs.seen_config_fingerprints.contains(&full.fingerprint);
    if unseen {
        let mut event = info_event(
            None,
            "run_config",
            format!(
                "configuration {} on {harness}/{model}: {} prompt file(s)",
                full.fingerprint,
                full.files.len()
            ),
        );
        event.model = Some(model.to_string());
        event.config = Some(full.clone());
        rs.seen_config_fingerprints.push(full.fingerprint.clone());
        record_event(workspace_root, rs, event)?;
    }
    rs.last_config_fingerprint = Some(full.fingerprint.clone());
    Ok(crate::fingerprint::ConfigRecord {
        files: Vec::new(),
        shown: crate::prompts::shown(),
        ..full
    })
}

fn usage_message(subject: &str, state_id: &str, model: &str, usage: &TokenUsage) -> String {
    format!(
        "{subject} ({state_id}) on {model} used {} tokens{} (input {}, output {}, cache write {}, cache read {}{})",
        usage.total_tokens(),
        if usage.estimated { " (estimated)" } else { "" },
        usage.input_tokens,
        usage.output_tokens,
        usage.cache_creation_input_tokens,
        usage.cache_read_input_tokens,
        if usage.cost_micro_usd > 0 {
            format!(", ${:.4}", usage.cost_usd())
        } else {
            String::new()
        }
    )
}

/// Create a detached temporary worktree at `sha` (named `<purpose>-<name>`) for a milestone's E2E
/// verification or a planner intervention, so the agent never runs in (or dirties) the live
/// integration checkout.
fn prepare_detached_checkout(
    workspace_root: &Path,
    worktree_mgr: &WorktreeManager,
    dag_path: &Path,
    purpose: &str,
    name: &str,
    sha: &str,
) -> Result<PathBuf, RunnerError> {
    prepare_detached_checkout_with(
        workspace_root,
        worktree_mgr,
        dag_path,
        purpose,
        name,
        sha,
        None,
    )
}

/// The environment of an agent working for scope `scope_id`: in a partial clone, `GIT_NO_LAZY_FETCH=1`
/// so a `git grep` or `git show` outside what was copied fails at once instead of fetching one
/// file at a time over the network.
fn scoped_git_env(workspace_root: &Path, scope_id: Option<&str>) -> Vec<(String, String)> {
    if scope_id.is_some() && crate::gitread::has_promisor_remote(workspace_root) {
        vec![("GIT_NO_LAZY_FETCH".into(), "1".into())]
    } else {
        Vec::new()
    }
}

/// [`prepare_detached_checkout`] that makes a sparse folder when given a set (a scoped milestone).
fn prepare_detached_checkout_with(
    workspace_root: &Path,
    worktree_mgr: &WorktreeManager,
    dag_path: &Path,
    purpose: &str,
    name: &str,
    sha: &str,
    sparse: Option<&crate::scope::SparseSet>,
) -> Result<PathBuf, RunnerError> {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let checkout = worktree_mgr.worktree_path_for(&format!("{purpose}-{slug}"))?;
    if checkout.exists() {
        // Left behind by a crashed run.
        cleanup_milestone_checkout(workspace_root, &checkout);
    }
    if let Some(parent) = checkout.parent() {
        std::fs::create_dir_all(parent).map_err(|source| RunnerError::StateIo {
            path: parent.display().to_string(),
            source,
        })?;
    }
    let checkout_str = checkout.to_string_lossy().to_string();
    if let Some(set) = sparse {
        run_git_in(
            workspace_root,
            &[
                "worktree",
                "add",
                "--detach",
                "--no-checkout",
                &checkout_str,
                sha,
            ],
        )?;
        if let Err(e) = crate::worktree::apply_sparse(&checkout, set) {
            cleanup_milestone_checkout(workspace_root, &checkout);
            return Err(e.into());
        }
    } else {
        run_git_in(
            workspace_root,
            &["worktree", "add", "--detach", &checkout_str, sha],
        )?;
    }

    #[cfg(unix)]
    {
        let root_nm = workspace_root.join("node_modules");
        let wt_nm = checkout.join("node_modules");
        let has_setup_commands =
            TicketDag::load_from_file(dag_path).is_ok_and(|dag| !dag.setup_commands.is_empty());
        if !has_setup_commands && root_nm.is_dir() && !wt_nm.exists() {
            let _ = std::os::unix::fs::symlink(&root_nm, &wt_nm);
        }
    }
    // The prompt points the agent at the ticket DAG; provide it when it is not tracked in git.
    if let Ok(rel) = dag_path.strip_prefix(workspace_root) {
        let dest = checkout.join(rel);
        if !dest.exists() {
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::copy(dag_path, &dest);
        }
    }
    Ok(checkout)
}

fn cleanup_milestone_checkout(workspace_root: &Path, checkout: &Path) {
    let wt_nm = checkout.join("node_modules");
    if let Ok(meta) = std::fs::symlink_metadata(&wt_nm) {
        if meta.file_type().is_symlink() {
            let _ = std::fs::remove_file(&wt_nm);
        }
    }
    let checkout_str = checkout.to_string_lossy().to_string();
    let _ = run_git_in(
        workspace_root,
        &["worktree", "remove", "--force", &checkout_str],
    );
    let _ = run_git_in(workspace_root, &["worktree", "prune"]);
    if checkout.exists() {
        let _ = std::fs::remove_dir_all(checkout);
    }
}
/// Removes the milestone checkout when dropped, so every exit path cleans up.
struct MilestoneCheckoutGuard<'a> {
    workspace_root: &'a Path,
    checkout: PathBuf,
}
impl Drop for MilestoneCheckoutGuard<'_> {
    fn drop(&mut self) {
        cleanup_milestone_checkout(self.workspace_root, &self.checkout);
    }
}
/// Run a milestone's `app_smoke` command in the milestone checkout and check its screenshot.
/// `Ok(Ok(path))`: it passed (the workspace-relative screenshot path); `Ok(Err(reason))`: the
/// milestone must be regressed with `reason`.
#[allow(clippy::too_many_arguments)]
fn run_app_smoke<C: CommandRunner + Sync>(
    workspace_root: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    command_runner: &C,
    milestone_id: &str,
    checkout: &Path,
    smoke: &str,
    head_sha: &str,
    (state_id, model): (&str, &str),
) -> Result<Result<String, String>, RunnerError> {
    let rel = crate::real_app::screenshot_rel_path(milestone_id);
    let absolute = workspace_root.join(&rel);
    if let Some(parent) = absolute.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // A picture left by an earlier run proves nothing about this commit.
    let _ = std::fs::remove_file(&absolute);
    let command = smoke.replace("{screenshot}", &absolute.to_string_lossy());
    let subject = milestone_subject(milestone_id);
    let log = CommandTracker {
        workspace_root,
        state_lock,
        subject: subject.clone(),
        label: "app smoke",
    }
    .run(command_runner, &command, checkout);
    if shutdown_requested() {
        return Ok(Ok(rel));
    }
    let check = if log.success {
        crate::real_app::check_screenshot(&absolute)
    } else {
        Err(format!(
            "the command exited with {}",
            log_exit_text(workspace_root, &log)
        ))
    };
    let (ok, message) = match &check {
        Ok(stats) => (
            true,
            rec(
                workspace_root,
                "app_smoke_passed",
                &[
                    ("head_sha", head_sha.to_string()),
                    ("screenshot", rel.clone()),
                    ("detail", stats.describe()),
                ],
            ),
        ),
        Err(problem) => (
            false,
            rec(
                workspace_root,
                "app_smoke_failed",
                &[
                    ("head_sha", head_sha.to_string()),
                    ("problem", problem.clone()),
                    ("command", log.command.clone()),
                    ("exit_code", log_exit_text(workspace_root, &log)),
                    ("screenshot", rel.clone()),
                    ("output", command_output_note(workspace_root, &log)),
                ],
            ),
        ),
    };
    post_gate(
        workspace_root,
        &subject,
        state_id,
        "app smoke",
        &log,
        ok,
        if ok { "passed" } else { "failed" },
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            subject,
            BoardKind::Review,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .meta("outcome", if ok { "approved" } else { "changes_requested" })
        .meta("screenshot", rel.clone()),
    );
    let mut event = milestone_event(milestone_id, "command_exit", state_id, model, message);
    event.command = Some(log.command.clone());
    event.exit_code = log.exit_code;
    {
        let mut guard = lock_state(state_lock);
        record_event(workspace_root, &mut guard.0, event)?;
        save_run_state(workspace_root, &guard.0)?;
    }
    Ok(match check {
        Ok(_) => Ok(rel),
        Err(problem) => Err(rec(
            workspace_root,
            "app_smoke_regress",
            &[
                ("problem", problem),
                ("command", log.command),
                ("screenshot", rel),
            ],
        )),
    })
}

fn milestone_event(
    milestone_id: &str,
    event_type: &str,
    state_id: &str,
    model: &str,
    message: String,
) -> RunEvent {
    let mut event = info_event(None, event_type, message);
    event.milestone_id = Some(milestone_id.to_string());
    event.state = Some(state_id.to_string());
    event.model = Some(model.to_string());
    event
}
/// Record a milestone E2E that did not pass: the event plus a `pending_milestone_replans` entry
/// (so the milestone is not re-dispatched until the planner has acted). The run continues.
fn record_milestone_failure(
    workspace_root: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    milestone_id: &str,
    reason: &str,
    event: RunEvent,
) -> Result<(), RunnerError> {
    post_board(
        workspace_root,
        BoardEntry::new(
            milestone_subject(milestone_id),
            BoardKind::Review,
            ORCHESTRATOR_ROLE,
            rec(
                workspace_root,
                "milestone_failed",
                &[("reason", reason.to_string())],
            ),
        )
        .meta("outcome", "changes_requested"),
    );
    let mut guard = lock_state(state_lock);
    let (ref mut rs, _) = *guard;
    rs.updated_at_epoch_secs = now_epoch_secs();
    // The autonomous planner turns the failure into fix ticket(s).
    if !rs
        .pending_milestone_replans
        .iter()
        .any(|r| r.milestone_id == milestone_id)
    {
        rs.pending_milestone_replans.push(MilestoneReplan {
            milestone_id: milestone_id.to_string(),
            reason: reason.to_string(),
        });
    }
    record_event(workspace_root, rs, event)?;
    save_run_state(workspace_root, rs)?;
    Ok(())
}

/// Trigger milestone-only Vision E2E (`e2e_vision` tier alias, or the milestone E2E state's own
/// `model`) strictly once all `required_tickets` of a `ReleaseMilestone` reach `Verified`.
///
/// The agent runs in a detached temporary worktree at the integration HEAD captured up front; on
/// success exactly that commit is tagged `<stable_tag_prefix><version>`. Nothing here aborts the
/// run: a harness error, a failing required command or a failed tag is recorded as an event plus a
/// `pending_milestone_replans` entry and the run continues.
#[allow(clippy::too_many_arguments)]
fn run_eligible_milestones<C>(
    workspace_root: &Path,
    dag_path: &Path,
    config: &PrismConfig,
    worktree_mgr: &WorktreeManager,
    registry: &dyn HarnessRegistry,
    command_runner: &C,
    state_lock: &Mutex<(RunState, TicketDag)>,
    stop: &StopSignal<'_>,
) -> Result<(), RunnerError>
where
    C: CommandRunner + Sync,
{
    let eligible_milestone_ids: Vec<String> = {
        let guard = lock_state(state_lock);
        eligible_milestone_ids(&guard.0, &guard.1)
    };

    if eligible_milestone_ids.is_empty() {
        return Ok(());
    }

    // The milestone-scope state: it runs once per milestone, never per ticket.
    let e2e_state = config
        .state_machines
        .implementation
        .states
        .iter()
        .find(|s| s.is_milestone_scope());
    let e2e_agent = milestone_agent(config);
    let e2e_role = e2e_agent.role.clone();
    let e2e_role = e2e_role.as_str();
    // Its agent: the role's own pair, or its fallback while that pair is out of usage. With
    // neither, the check waits (or, past the longest allowed wait, is left for a human).
    // A milestone-scope `commands` step runs its commands and dispatches no agent.
    let is_commands_step = e2e_state.is_some_and(|s| s.step_kind() == StepKind::Commands);
    let (pair, on_fallback) = if is_commands_step {
        (AgentPair::new("", "commands"), false)
    } else {
        let mut guard = lock_state(state_lock);
        let (ref mut rs, _) = *guard;
        match choose_for(config, rs, &e2e_agent) {
            AgentChoice::Run { pair, fallback } => (pair, fallback),
            AgentChoice::Wait { waiting_on } => {
                let wait = find_usage_wait(config, rs, &waiting_on).cloned();
                if let Some(wait) = wait.filter(|w| w.gave_up) {
                    let reason = usage_give_up_reason(
                        workspace_root,
                        &wait,
                        config.runner_config().max_usage_wait_secs,
                    );
                    for milestone_id in &eligible_milestone_ids {
                        mark_needs_human(
                            workspace_root,
                            rs,
                            &PlanSubject::Milestone(milestone_id.clone()),
                            ORCHESTRATOR_ROLE,
                            &reason,
                        )?;
                    }
                    rs.updated_at_epoch_secs = now_epoch_secs();
                    save_run_state(workspace_root, rs)?;
                }
                return Ok(());
            }
        }
    };
    let agent_use = AgentUse::new(&pair, on_fallback);
    crate::prompts::begin_read_log();
    let e2e_state_id = e2e_state
        .map(|s| s.id.clone())
        .unwrap_or_else(|| StateRole::MilestoneE2e.as_str().to_string());
    // Messages name the check by the state's own label (the default machines call it
    // "Milestone E2E & Stable release"), never by a hardcoded name.
    let e2e_label = e2e_state
        .map(|s| s.label.trim().to_string())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| "Milestone E2E".to_string());
    let e2e_label = e2e_label.as_str();
    let e2e_model = pair.model.clone();
    let adapter = if is_commands_step {
        None
    } else {
        Some(registry.adapter(&pair.harness))
    };
    let required_commands: Vec<String> = e2e_state
        .map(|s| s.required_commands.clone())
        .unwrap_or_default();
    let backoff_secs = config.runner_config().backoff_secs;

    for milestone_id in eligible_milestone_ids {
        if stop.requested() {
            break;
        }
        let (milestone, domain_profile, project_summary, ui_guide) = {
            let guard = lock_state(state_lock);
            let m = guard
                .1
                .milestones
                .iter()
                .find(|m| m.id == milestone_id)
                .cloned();
            (
                m,
                guard.0.domain_profile.clone(),
                guard.1.summary_for_prompts().to_string(),
                guard.1.conventions.ui_guide.clone(),
            )
        };
        let Some(milestone) = milestone else {
            continue;
        };
        // A scoped milestone is verified by its scope's milestone checks, not the project-wide
        // required commands.
        let milestone_scope = load_scope(workspace_root, milestone.scope.as_deref());
        let required_commands: Vec<String> = match milestone_scope.as_ref() {
            Some(scope) if !scope.checks.milestone.is_empty() => scope.checks.milestone.clone(),
            _ => required_commands.clone(),
        };

        // (a) Pin the commit under test first, then verify it in a detached temporary worktree.
        let prepared = run_git_in(workspace_root, &["rev-parse", "HEAD"])
            .map(|out| out.trim().to_string())
            .and_then(|sha| {
                let sparse = crate::scope::sparse_set_for(
                    workspace_root,
                    config,
                    milestone.scope.as_deref(),
                )
                .map_err(RunnerError::TicketAction)?;
                prepare_detached_checkout_with(
                    workspace_root,
                    worktree_mgr,
                    dag_path,
                    "milestone-e2e",
                    &milestone.id,
                    &sha,
                    sparse.as_ref(),
                )
                .map(|checkout| (sha, checkout))
            });
        let prepared = match (&adapter, prepared) {
            (Some(Err(err)), _) => Err(RunnerError::TicketAction(format!(
                "harness '{}' could not be started: {err}",
                pair.harness
            ))),
            (_, prepared) => prepared,
        };
        let (head_sha, checkout) = match prepared {
            Ok(prepared) => prepared,
            Err(err) => {
                let reason = rec(
                    workspace_root,
                    "milestone_could_not_start",
                    &[
                        ("milestone_id", milestone.id.to_string()),
                        ("e2e_label", e2e_label.to_string()),
                        ("err", err.to_string()),
                    ],
                );
                record_milestone_failure(
                    workspace_root,
                    state_lock,
                    &milestone.id,
                    &reason,
                    milestone_event(
                        &milestone.id,
                        "error",
                        &e2e_state_id,
                        &e2e_model,
                        reason.clone(),
                    ),
                )?;
                continue;
            }
        };
        let _checkout_guard = MilestoneCheckoutGuard {
            workspace_root,
            checkout: checkout.clone(),
        };

        // The plan's setup commands prepare the milestone checkout like any worktree.
        let setup_commands = with_scope_setup(
            lock_state(state_lock).1.setup_commands.clone(),
            milestone_scope.as_ref(),
        );
        let setup_tracker = CommandTracker {
            workspace_root,
            state_lock,
            subject: milestone_subject(&milestone.id),
            label: "milestone setup",
        };
        if let Err(failed) = run_setup_commands(
            command_runner,
            &setup_commands,
            &checkout,
            Some(&setup_tracker),
        ) {
            if shutdown_requested() {
                return Ok(());
            }
            let reason = setup_failed_reason(workspace_root, &failed, "the milestone checkout");
            let mut event = milestone_event(
                &milestone.id,
                "error",
                &e2e_state_id,
                &e2e_model,
                reason.clone(),
            );
            event.command = Some(failed.command.clone());
            event.exit_code = failed.exit_code;
            record_milestone_failure(workspace_root, state_lock, &milestone.id, &reason, event)?;
            let mut guard = lock_state(state_lock);
            mark_needs_human(
                workspace_root,
                &mut guard.0,
                &PlanSubject::Milestone(milestone.id.clone()),
                ORCHESTRATOR_ROLE,
                &reason,
            )?;
            save_run_state(workspace_root, &guard.0)?;
            continue;
        }

        let m_subject = milestone_subject(&milestone.id);
        // The check's scratch folder ends with the check, on every exit path.
        let _scratch = ScratchGuard::new(
            workspace_root,
            config,
            format!("milestone-{}", milestone.id),
            m_subject.clone(),
            true,
        );
        let mut milestone_denials: Vec<String> = Vec::new();
        let agent_signal: AgentSignal = if is_commands_step {
            AgentSignal::Advance {
                setup_commands_add: Vec::new(),
                same_failure_as_last: false,
                target_state: None,
                summary: format!("{} command(s) of '{e2e_label}'", required_commands.len()),
                notes: None,
            }
        } else {
            let thread_block = {
                let board = read_board(workspace_root).unwrap_or_default();
                let parents: Vec<(String, String)> = {
                    let guard = lock_state(state_lock);
                    milestone
                        .required_tickets
                        .iter()
                        .map(|id| (id.clone(), ticket_title(&guard.1, id)))
                        .collect()
                };
                let labels = crate::prompts::labels(workspace_root);
                render_prompt_sections_with(
                    &board,
                    &ThreadContext {
                        subject: milestone_subject(&milestone.id),
                        thread_heading: labels.get("thread_milestone").cloned().unwrap_or_default(),
                        parents,
                        in_progress: Vec::new(),
                    },
                    config.runner_config().thread_budget_chars,
                    &labels,
                )
            };
            let spec_path = Some(config.planning.spec_path.trim())
                .filter(|p| !p.is_empty() && checkout.join(p).is_file());
            // Role instructions are read from disk for every dispatch.
            let vision_state_spec =
                e2e_state.and_then(|s| load_agent_spec_for(workspace_root, s, e2e_role));
            let design = crate::design::context(
                &config.design_config(),
                &ui_guide,
                &domain_profile,
                &checkout,
                workspace_root,
            );
            let prompt = build_milestone_vision_prompt(
                workspace_root,
                &milestone,
                vision_state_spec.as_deref(),
                &domain_profile,
                &project_summary,
                &head_sha,
                &required_commands,
                spec_path,
                &thread_block,
                &design,
            );

            let invocation = HarnessInvocation {
                working_dir: checkout.clone(),
                prompt,
                model: Some(e2e_model.clone()),
                skill_file: None,
                env: vec![
                    ("PRISM_MILESTONE_ID".into(), milestone.id.clone()),
                    (
                        "PRISM_SCRATCH".into(),
                        scratch_dir_for(workspace_root, &format!("milestone-{}", milestone.id)),
                    ),
                    ("PRISM_MILESTONE_VERSION".into(), milestone.version.clone()),
                    ("PRISM_MILESTONE_SHA".into(), head_sha.clone()),
                    ("PRISM_DOMAIN_PROFILE".into(), domain_profile.clone()),
                    ("PRISM_MODEL".into(), e2e_model.clone()),
                    ("PRISM_HARNESS".into(), pair.harness.clone()),
                    ("PRISM_ROLE".into(), e2e_role.to_string()),
                    ("PRISM_VISUAL_TIER".into(), "milestone_vision_e2e".into()),
                    (
                        "PRISM_EXECUTION_PHASE".into(),
                        "milestone_vision_e2e".into(),
                    ),
                    (
                        "PRISM_WORKSPACE_ROOT".into(),
                        workspace_root.display().to_string(),
                    ),
                ]
                .into_iter()
                .chain(scoped_git_env(workspace_root, milestone.scope.as_deref()))
                .collect(),
                resume_session: None,
            };

            {
                let mut guard = lock_state(state_lock);
                guard.0.updated_at_epoch_secs = now_epoch_secs();
                record_event(
                    workspace_root,
                    &mut guard.0,
                    milestone_event(
                        &milestone.id,
                        "info",
                        &e2e_state_id,
                        &e2e_model,
                        format!(
                            "Dispatching Milestone {} ({}) {e2e_label} to {} at {} in {}",
                            milestone.id,
                            milestone.version,
                            e2e_model,
                            head_sha,
                            checkout.display()
                        ),
                    ),
                )?;
                save_run_state(workspace_root, &guard.0)?;
            }

            // (c) A harness error never propagates out of the run. Provider outages are retried with
            // the same back-off as ticket dispatches first.
            let Some(Ok(adapter)) = adapter.as_ref() else {
                continue;
            };
            let mut backoff_attempts = 0usize;
            let mut limit_captured = false;
            let milestone_step = ActiveStepGuard::begin(
                workspace_root,
                state_lock,
                ActiveStep::agent(
                    &m_subject,
                    &e2e_state_id,
                    &format!("{} / {}", pair.harness, e2e_model),
                    now_epoch_secs(),
                ),
            );
            let invoked = loop {
                match adapter.invoke(&invocation) {
                    Ok(out) => break Ok(out),
                    Err(err) => {
                        if !limit_captured && !shutdown_requested() {
                            if let Some(limit) =
                                usage_limit_from_error(workspace_root, &err, now_epoch_secs())
                            {
                                limit_captured = true;
                                if let Some(probe) = capture_usage_limit(
                                    workspace_root,
                                    config,
                                    registry,
                                    &pair,
                                    Some(e2e_role),
                                    Some(&milestone_subject(&milestone.id)),
                                    &err,
                                    &limit,
                                )
                                .cross_check
                                {
                                    account_probe(state_lock, &probe);
                                }
                            }
                        }
                        let delay = backoff_secs.get(backoff_attempts).copied();
                        match delay {
                            Some(delay_secs)
                                if !stop.requested()
                                    && harness_error_is_provider_unavailable(
                                        workspace_root,
                                        &err,
                                    ) =>
                            {
                                backoff_attempts += 1;
                                let mut guard = lock_state(state_lock);
                                record_event(
                                workspace_root,
                                &mut guard.0,
                                milestone_event(
                                    &milestone.id,
                                    "info",
                                    &e2e_state_id,
                                    &e2e_model,
                                    format!(
                                        "Provider unavailable for Milestone {} {e2e_label}; backing off {delay_secs}s before retry {backoff_attempts}/{}: {}",
                                        milestone.id,
                                        backoff_secs.len(),
                                        tail_output(&err.to_string(), 400)
                                    ),
                                ),
                            )?;
                                save_run_state(workspace_root, &guard.0)?;
                                drop(guard);
                                sleep_unless_stopped(Duration::from_secs(delay_secs), stop);
                            }
                            _ => break Err(err),
                        }
                    }
                }
            };
            drop(milestone_step);
            let output = match invoked {
                Ok(out) => out,
                Err(err) => {
                    if shutdown_requested() {
                        // PRISM killed the agent itself; the milestone is simply retried next run.
                        return Ok(());
                    }
                    // Out of usage: the pair is marked exhausted and the check is not failed. It is
                    // dispatched again on the fallback pair, or when the pair is back.
                    if let Some(limit) =
                        usage_limit_from_error(workspace_root, &err, now_epoch_secs())
                    {
                        let mut guard = lock_state(state_lock);
                        let wait = mark_pair_exhausted(&mut guard.0, config, &pair, &limit);
                        let mut event = milestone_event(
                            &milestone.id,
                            "usage_wait",
                            &e2e_state_id,
                            &e2e_model,
                            format!(
                                "Milestone {} {e2e_label}: {} is out of usage ({}); waiting {}.",
                                milestone.id,
                                pair.label(),
                                truncate_output(&limit.reason, 300),
                                usage_wait_until(
                                    workspace_root,
                                    wait.resume_at_epoch_secs,
                                    wait.next_probe_at_epoch_secs
                                )
                            ),
                        );
                        event.agent = Some(agent_use.clone());
                        record_event(workspace_root, &mut guard.0, event)?;
                        save_run_state(workspace_root, &guard.0)?;
                        return Ok(());
                    }
                    let reason = rec(
                        workspace_root,
                        "milestone_harness_failed",
                        &[
                            ("milestone_id", milestone.id.to_string()),
                            ("e2e_label", e2e_label.to_string()),
                            ("error", tail_output(&err.to_string(), 1500).to_string()),
                        ],
                    );
                    record_milestone_failure(
                        workspace_root,
                        state_lock,
                        &milestone.id,
                        &reason,
                        milestone_event(
                            &milestone.id,
                            "error",
                            &e2e_state_id,
                            &e2e_model,
                            reason.clone(),
                        ),
                    )?;
                    continue;
                }
            };

            // Token accounting for the milestone dispatch.
            {
                let usage = dispatch_usage(&output, &invocation.prompt);
                let mut guard = lock_state(state_lock);
                let rs = &mut guard.0;
                accumulate_priced_usage(workspace_root, config, rs, &agent_use, e2e_role, &usage);
                let mut event = milestone_event(
                    &milestone.id,
                    "usage",
                    &e2e_state_id,
                    &e2e_model,
                    usage_message(
                        &format!("Milestone {}", milestone.id),
                        &e2e_state_id,
                        &e2e_model,
                        &usage,
                    ),
                );
                event.tokens = Some(usage.total_tokens() as usize);
                event.estimated = usage.estimated;
                event.usage = Some(usage);
                event.agent = Some(agent_use.clone());
                event.config = Some(dispatch_config(
                    workspace_root,
                    config,
                    rs,
                    &pair.harness,
                    &e2e_model,
                )?);
                record_event(workspace_root, rs, event)?;
                save_run_state(workspace_root, rs)?;
            }

            post_board(
                workspace_root,
                BoardEntry::new(
                    m_subject.clone(),
                    BoardKind::Attempt,
                    e2e_role,
                    rec(
                        workspace_root,
                        "attempt",
                        &[
                            ("signal", output.signal.kind().to_string()),
                            ("text", output.signal.text().trim().to_string()),
                        ],
                    ),
                )
                .model(e2e_model.clone())
                .state(e2e_state_id.clone())
                .meta("harness", pair.harness.clone())
                .meta("fallback", on_fallback)
                .meta("signal", output.signal.kind())
                .meta("commit", head_sha.clone()),
            );
            if let Some(notes) = output.signal.notes() {
                post_board(
                    workspace_root,
                    BoardEntry::new(m_subject.clone(), BoardKind::Comment, e2e_role, notes)
                        .model(e2e_model.clone())
                        .state(e2e_state_id.clone()),
                );
            }

            // Commands the harness refused during the dispatch are recorded like a ticket's.
            let mut seen: Vec<String> = Vec::new();
            for d in &output.permission_denials {
                if !seen.contains(&d.command) {
                    seen.push(d.command.clone());
                }
            }
            if !seen.is_empty() {
                let note = rec(
                    workspace_root,
                    "permission_denials_noted",
                    &[("commands", denial_list(&seen))],
                );
                post_board(
                    workspace_root,
                    BoardEntry::new(
                        m_subject.clone(),
                        BoardKind::Comment,
                        ORCHESTRATOR_ROLE,
                        note.clone(),
                    )
                    .model(e2e_model.clone())
                    .state(e2e_state_id.clone())
                    .meta("outcome", "permission_denials"),
                );
                let mut guard = lock_state(state_lock);
                record_event(
                    workspace_root,
                    &mut guard.0,
                    milestone_event(&milestone.id, "info", &e2e_state_id, &e2e_model, note),
                )?;
                save_run_state(workspace_root, &guard.0)?;
            }
            milestone_denials = seen;

            // (d) Rust runs the milestone state's required commands in the same checkout and only
            // accepts `Advance` when they all pass.
            output.signal
        };
        let mut signal = agent_signal;
        // A verifier that declares a deviation (a substituted check, a harness that fakes the
        // app) does not get the milestone tagged.
        if !is_commands_step && matches!(signal, AgentSignal::Advance { .. }) {
            let markers = crate::screening::Markers::load(workspace_root);
            match crate::screening::screen(&markers, &signal, crate::screening::Author::Implementer)
            {
                crate::screening::Screen::Deviation { marker, text } => {
                    signal = AgentSignal::Regress {
                        target_state: String::new(),
                        reason: render_note(
                            workspace_root,
                            "reasons/declared-deviation",
                            &PromptData::new()
                                .set("role", e2e_role.to_string())
                                .set("state.id", e2e_state_id.clone())
                                .set("marker", marker)
                                .set("text", text.trim().to_string()),
                        ),
                        notes: None,
                        scope: None,
                    };
                }
                crate::screening::Screen::Environment { reason, .. } => {
                    signal = AgentSignal::Blocked {
                        reason: render_note(
                            workspace_root,
                            "reasons/environment-blocker",
                            &PromptData::new().set("reason", reason.trim().to_string()),
                        ),
                        notes: None,
                        kind: Some("environment".into()),
                    };
                }
                crate::screening::Screen::Pass | crate::screening::Screen::Decision => {}
            }
        }
        if matches!(signal, AgentSignal::Advance { .. }) && !required_commands.is_empty() {
            for cmd_str in &required_commands {
                let log = CommandTracker {
                    workspace_root,
                    state_lock,
                    subject: milestone_subject(&milestone.id),
                    label: "milestone check",
                }
                .run(
                    command_runner,
                    &expand_scope_placeholders(
                        workspace_root,
                        &checkout,
                        milestone_scope.as_ref(),
                        cmd_str,
                    ),
                    &checkout,
                );
                if shutdown_requested() {
                    return Ok(());
                }
                let mut event = milestone_event(
                    &milestone.id,
                    "command_exit",
                    &e2e_state_id,
                    &e2e_model,
                    if log.success {
                        format!(
                            "milestone required_command `{}` passed (exit 0)",
                            log.command
                        )
                    } else {
                        format!(
                            "milestone required_command `{}` failed ({}): {}",
                            log.command,
                            log_exit_text(workspace_root, &log),
                            command_output_note(workspace_root, &log)
                        )
                    },
                );
                event.command = Some(log.command.clone());
                event.exit_code = log.exit_code;
                post_gate(
                    workspace_root,
                    &m_subject,
                    &e2e_state_id,
                    "milestone required command",
                    &log,
                    log.success,
                    if log.success { "passed" } else { "failed" },
                );
                {
                    let mut guard = lock_state(state_lock);
                    record_event(workspace_root, &mut guard.0, event)?;
                    save_run_state(workspace_root, &guard.0)?;
                }
                if !log.success {
                    signal = AgentSignal::Regress {
                        target_state: String::new(),
                        reason: rec(
                            workspace_root,
                            "milestone_command_failed",
                            &[
                                ("command", log.command.to_string()),
                                ("exit_code", log_exit_text(workspace_root, &log)),
                                ("head_sha", head_sha.to_string()),
                                (
                                    "output",
                                    command_output_note(workspace_root, &log).to_string(),
                                ),
                            ],
                        ),
                        notes: None,
                        scope: None,
                    };
                    break;
                }
            }
        }

        // The real-app smoke check: launch the built app, screenshot it, and fail the milestone
        // when the picture is missing or blank.
        let mut app_screenshot: Option<String> = None;
        if matches!(signal, AgentSignal::Advance { .. }) {
            let smoke = {
                let guard = lock_state(state_lock);
                // An app-only gate: the default flow must declare it (a pure-RTL project does not).
                config
                    .runner_config()
                    .app_smoke
                    .filter(|c| !c.trim().is_empty())
                    .filter(|_| config.state_machines.has_app_gates(None))
                    .or_else(|| {
                        Some(guard.1.conventions.app_smoke.clone()).filter(|c| !c.trim().is_empty())
                    })
                    .filter(|_| config.state_machines.has_app_gates(None))
            };
            if let Some(smoke) = smoke {
                match run_app_smoke(
                    workspace_root,
                    state_lock,
                    command_runner,
                    &milestone.id,
                    &checkout,
                    &smoke,
                    &head_sha,
                    (&e2e_state_id, &e2e_model),
                ) {
                    Ok(Ok(rel)) => app_screenshot = Some(rel),
                    Ok(Err(reason)) => {
                        signal = AgentSignal::Regress {
                            target_state: String::new(),
                            reason,
                            notes: None,
                            scope: None,
                        }
                    }
                    Err(err) => return Err(err),
                }
                if shutdown_requested() {
                    return Ok(());
                }
            }
        }

        // The check stopped because its agent was refused commands: ONE permission card, with
        // the allowable parts. A stop for any other reason keeps its own route.
        if !milestone_denials.is_empty()
            && milestone_refusal_explains_stop(&signal, &milestone_denials)
        {
            raise_milestone_permission_card(
                workspace_root,
                state_lock,
                &milestone.id,
                &e2e_state_id,
                &e2e_model,
                e2e_role,
                &milestone_denials,
            )?;
            continue;
        }
        // A ticket whose description contradicts its criteria or tests is the planner's to
        // settle (it amends the ticket and picks the reading the reviewer recommends), not a
        // person's.
        let contradiction = match &signal {
            AgentSignal::Blocked { reason, kind, .. } => {
                !kind
                    .as_deref()
                    .is_some_and(|k| k.trim().eq_ignore_ascii_case("environment"))
                    && crate::screening::Markers::load(workspace_root).is_contradiction(reason)
            }
            AgentSignal::Regress { reason, .. }
            | AgentSignal::EscalateToPlanning { reason, .. } => {
                crate::screening::Markers::load(workspace_root).is_contradiction(reason)
            }
            AgentSignal::Advance { .. } => false,
        };
        let plan_scope = signal.is_plan_scope();
        if contradiction {
            let reason = match &signal {
                AgentSignal::Blocked { reason, .. }
                | AgentSignal::Regress { reason, .. }
                | AgentSignal::EscalateToPlanning { reason, .. } => reason.clone(),
                AgentSignal::Advance { .. } => String::new(),
            };
            review::hold_milestone_for_review(
                workspace_root,
                state_lock,
                &milestone.id,
                e2e_role,
                &reason,
                true,
                milestone_event(
                    &milestone.id,
                    "escalation",
                    &e2e_state_id,
                    &e2e_model,
                    format!(
                        "Milestone {} {e2e_label} found a ticket that contradicts its own criteria; the planner settles it: {reason}",
                        milestone.id
                    ),
                ),
            )?;
            continue;
        }
        match signal {
            AgentSignal::Advance { summary, .. } => {
                let tag_name = format!("{}{}", config.git.stable_tag_prefix, milestone.version);
                // (b) Tag exactly the verified commit, not whatever HEAD has become since
                // (-f updates the tag if the milestone is re-verified in test/recovery).
                if let Err(err) = run_git_in(workspace_root, &["tag", "-f", &tag_name, &head_sha]) {
                    let reason = rec(
                        workspace_root,
                        "milestone_tag_failed",
                        &[
                            ("milestone_id", milestone.id.to_string()),
                            ("e2e_label", e2e_label.to_string()),
                            ("head_sha", head_sha.to_string()),
                            ("tag_name", tag_name.to_string()),
                            ("err", err.to_string()),
                        ],
                    );
                    record_milestone_failure(
                        workspace_root,
                        state_lock,
                        &milestone.id,
                        &reason,
                        milestone_event(
                            &milestone.id,
                            "error",
                            &e2e_state_id,
                            &e2e_model,
                            reason.clone(),
                        ),
                    )?;
                    continue;
                }

                // Optionally invoke Slice 5's Stand-Up Review Reel when [standup_review].enabled = true.
                // The reel is an optional artifact: failing to produce it never fails the milestone.
                let mut standup_artifact: Option<String> = None;
                let mut standup_error: Option<String> = None;
                let standup_cfg = config.standup_review_config();
                if standup_cfg.enabled {
                    let manifest_path =
                        default_manifest_path(workspace_root, &standup_cfg, &milestone.id);
                    if manifest_path.is_file() {
                        let current_dag = { lock_state(state_lock).1.clone() };
                        let use_mock_capture = standup_cfg.tts_engine.eq_ignore_ascii_case("mock")
                            || std::env::var("PRISM_MOCK_PLAYWRIGHT").as_deref() == Ok("1");
                        let capture_adapter: Box<dyn PlaywrightCaptureAdapter> = if use_mock_capture
                        {
                            Box::new(MockPlaywrightAdapter)
                        } else {
                            Box::new(CliPlaywrightAdapter::default())
                        };
                        let generated: Result<String, StandupError> =
                            build_tts_adapter(&standup_cfg.tts_engine).and_then(|tts_adapter| {
                                generate_milestone_review(
                                    workspace_root,
                                    &standup_cfg,
                                    &current_dag,
                                    &milestone.id,
                                    &manifest_path,
                                    capture_adapter.as_ref(),
                                    tts_adapter.as_ref(),
                                )
                                .map(|report| report.review_artifact_rel)
                            });
                        match generated {
                            Ok(rel) => standup_artifact = Some(rel),
                            Err(err) => standup_error = Some(err.to_string()),
                        }
                    }
                }
                post_board(
                    workspace_root,
                    BoardEntry::new(
                        m_subject.clone(),
                        BoardKind::Review,
                        e2e_role,
                        rec(
                            workspace_root,
                            "milestone_passed",
                            &[
                                ("head_sha", head_sha.to_string()),
                                ("tag_name", tag_name.to_string()),
                                ("summary", summary.trim().to_string()),
                            ],
                        ),
                    )
                    .model(e2e_model.clone())
                    .state(e2e_state_id.clone())
                    .meta("outcome", "approved")
                    .meta("tag", tag_name.clone())
                    .meta("screenshot", app_screenshot.clone().unwrap_or_default()),
                );
                let mut guard = lock_state(state_lock);
                let (ref mut rs, ref mut dag) = *guard;
                if let Some(m) = dag.milestones.iter_mut().find(|m| m.id == milestone.id) {
                    m.vision_e2e_passed = true;
                    m.stable_git_tag = Some(tag_name.clone());
                    if let Some(ref rel) = standup_artifact {
                        m.standup_review_artifact = Some(rel.clone());
                    }
                }
                if !rs.milestones_completed.contains(&milestone.id) {
                    rs.milestones_completed.push(milestone.id.clone());
                }
                rs.updated_at_epoch_secs = now_epoch_secs();
                if let Some(err) = standup_error {
                    record_event(
                        workspace_root,
                        rs,
                        milestone_event(
                            &milestone.id,
                            "error",
                            &e2e_state_id,
                            &e2e_model,
                            format!(
                                "Stand-up review reel for milestone {} was not generated (milestone still passes): {err}",
                                milestone.id
                            ),
                        ),
                    )?;
                }
                let extras = format!(
                    "{}{}",
                    standup_artifact
                        .as_ref()
                        .map(|a| format!(" (stand-up reel: {a})"))
                        .unwrap_or_default(),
                    app_screenshot
                        .as_ref()
                        .map(|a| format!(" (real-app screenshot: {a})"))
                        .unwrap_or_default()
                );
                let mut event = milestone_event(
                    &milestone.id,
                    "milestone_e2e",
                    &e2e_state_id,
                    &e2e_model,
                    format!(
                        "Milestone {} ({}) passed {e2e_label} on {} and tagged {} at {}{}: {}",
                        milestone.id,
                        milestone.version,
                        e2e_model,
                        tag_name,
                        head_sha,
                        extras,
                        summary
                    ),
                );
                event.command = Some(format!("git tag -f {tag_name} {head_sha}"));
                event.exit_code = Some(0);
                record_event(workspace_root, rs, event)?;
                dag.save_to_file(dag_path)?;
                save_run_state(workspace_root, rs)?;
            }
            AgentSignal::EscalateToPlanning {
                target_planning_state,
                reason,
                ..
            }
            | AgentSignal::Regress {
                target_state: target_planning_state,
                reason,
                ..
            } => {
                // The high-stakes reviewer's findings that cross slices go to the planner as a
                // review subject instead of the plain milestone replan.
                if plan_scope && e2e_role == HIGH_STAKES_ROLE {
                    review::hold_milestone_for_review(
                        workspace_root,
                        state_lock,
                        &milestone.id,
                        e2e_role,
                        &reason,
                        false,
                        milestone_event(
                            &milestone.id,
                            "escalation",
                            &e2e_state_id,
                            &e2e_model,
                            format!(
                                "Milestone {} {e2e_label} found problems outside any one slice (target: {target_planning_state}); the planner plans the fix: {reason}",
                                milestone.id
                            ),
                        ),
                    )?;
                    continue;
                }
                record_milestone_failure(
                    workspace_root,
                    state_lock,
                    &milestone.id,
                    &reason,
                    milestone_event(
                        &milestone.id,
                        "escalation",
                        &e2e_state_id,
                        &e2e_model,
                        format!(
                            "Milestone {} {e2e_label} did not pass (target: {target_planning_state}): {reason}",
                            milestone.id
                        ),
                    ),
                )?;
            }
            AgentSignal::Blocked { reason, .. } => {
                // An explicit `blocked` is a request for a human: never handed to the planner.
                record_milestone_failure(
                    workspace_root,
                    state_lock,
                    &milestone.id,
                    &reason,
                    milestone_event(
                        &milestone.id,
                        "escalation",
                        &e2e_state_id,
                        &e2e_model,
                        format!("Milestone {} {e2e_label} blocked: {reason}", milestone.id),
                    ),
                )?;
                let mut guard = lock_state(state_lock);
                let (ref mut rs, _) = *guard;
                mark_needs_human(
                    workspace_root,
                    rs,
                    &PlanSubject::Milestone(milestone.id.clone()),
                    e2e_role,
                    &rec(
                        workspace_root,
                        "needs_human_milestone_blocked",
                        &[("reason", reason.to_string())],
                    ),
                )?;
                rs.status = RunStatus::Blocked;
                save_run_state(workspace_root, rs)?;
            }
        }
    }
    Ok(())
}
fn persist_ticket_update(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ts: &TicketRunState,
    event: Option<RunEvent>,
) -> Result<(), RunnerError> {
    let mut guard = lock_state(state_lock);
    let (ref mut rs, ref mut dag) = *guard;
    // A newly raised escalation goes on the ticket's thread (the planner and humans read it there).
    let previous_escalation = rs
        .tickets
        .get(&ts.ticket_id)
        .and_then(|prev| prev.escalation.as_ref());
    if let Some(esc) = ts.escalation.as_ref().filter(|e| !e.resolved) {
        if previous_escalation != Some(esc) {
            post_board(
                workspace_root,
                BoardEntry::new(
                    ts.ticket_id.clone(),
                    BoardKind::Comment,
                    ORCHESTRATOR_ROLE,
                    rec(
                        workspace_root,
                        "escalated",
                        &[
                            ("kind", esc.kind.to_string()),
                            ("reason", esc.reason.to_string()),
                        ],
                    ),
                )
                .state(ts.state_machine.current_state().id.clone())
                .meta("outcome", "blocked")
                .meta("escalation_kind", esc.kind.clone()),
            );
        }
    }

    rs.tickets.insert(ts.ticket_id.clone(), ts.clone());
    if let Some(ev) = event {
        record_event(workspace_root, rs, ev)?;
    }
    flush_prompt_notices(workspace_root, rs)?;
    rs.updated_at_epoch_secs = now_epoch_secs();

    if let Some(ticket) = dag.tickets.iter_mut().find(|t| t.id == ts.ticket_id) {
        ticket.status = ts.status;
        ticket.implementation_state = ts.state_machine.current_state().id.clone();
        ticket.worktree_branch = ts.worktree_branch.clone();
        ticket.model_assignment.context_tokens = ts.context_tokens;
    }

    save_run_state(workspace_root, rs)?;
    dag.save_to_file(dag_path)?;
    Ok(())
}

/// The role instructions of `state`, read from the workspace on every dispatch (a missing or
/// empty built-in file is written from its factory default first).
fn load_agent_spec(workspace_root: &Path, state: &StateDefinition) -> Option<String> {
    crate::prompts::read_agent_spec(workspace_root, state.agent_spec.as_deref()?)
}

/// Workspace file with the high-stakes reviewer's instructions.
const HIGH_STAKES_AGENT_FILE: &str = ".prism/agents/high-stakes-reviewer.md";

/// [`load_agent_spec`] for a dispatch that runs as `role`: the high-stakes reviewer reads its own
/// role file after the state's.
fn load_agent_spec_for(
    workspace_root: &Path,
    state: &StateDefinition,
    role: &str,
) -> Option<String> {
    let own = load_agent_spec(workspace_root, state);
    if role != HIGH_STAKES_ROLE {
        return own;
    }
    let extra = crate::prompts::read_agent_spec(workspace_root, HIGH_STAKES_AGENT_FILE);
    match (own, extra) {
        (Some(own), Some(extra)) => Some(format!("{}\n\n{}", own.trim_end(), extra.trim())),
        (own, extra) => own.or(extra),
    }
}

/// The planner guidance of the workspace: the role instructions of every planning state except
/// discovery (`spec-architect.md` and `slice-planner.md` by default), read from disk.
pub fn planner_guidance(workspace_root: &Path, config: &PrismConfig) -> String {
    config
        .state_machines
        .planning
        .states
        .iter()
        .filter(|s| !s.id.contains("discovery"))
        .filter_map(|s| s.agent_spec.as_deref())
        .filter_map(|rel| crate::prompts::read_agent_spec(workspace_root, rel))
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The planner guidance for prompts that cut or re-cut slices (a capability area, a planner
/// pass): the role instructions of the decomposition state only (`slice-planner.md` by default).
/// The stack, scaffold and specification rules only matter for the outline. Falls back to
/// [`planner_guidance`] when no planning state is named for decomposition.
pub fn slice_planner_guidance(workspace_root: &Path, config: &PrismConfig) -> String {
    let own = config
        .state_machines
        .planning
        .states
        .iter()
        .filter(|s| s.id.contains("decomposition"))
        .filter_map(|s| s.agent_spec.as_deref())
        .filter_map(|rel| crate::prompts::read_agent_spec(workspace_root, rel))
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    if own.is_empty() {
        planner_guidance(workspace_root, config)
    } else {
        own
    }
}

/// Turn what the prompt store reported for this workspace (a file populated from its factory
/// default mid-run, an unknown placeholder, a missing file) into run events and board notes.
fn flush_prompt_notices(workspace_root: &Path, rs: &mut RunState) -> Result<(), RunnerError> {
    for notice in crate::prompts::take_notices(workspace_root) {
        let message = match notice.kind.as_str() {
            "populated" => rec(
                workspace_root,
                "prompt_populated",
                &[("file", notice.file.to_string())],
            ),
            "unknown_placeholder" => rec(
                workspace_root,
                "prompt_unknown_placeholder",
                &[
                    ("file", notice.file.to_string()),
                    ("placeholder", format!("{{{{{}}}}}", notice.detail)),
                ],
            ),
            _ => rec(
                workspace_root,
                "prompt_problem",
                &[
                    ("file", notice.file.to_string()),
                    ("detail", notice.detail.to_string()),
                ],
            ),
        };
        post_board(
            workspace_root,
            BoardEntry::new(
                crate::board::GENERAL_SUBJECT,
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", format!("prompt_{}", notice.kind))
            .meta("file", notice.file.clone()),
        );
        let event_type = if notice.kind == "populated" {
            "info"
        } else {
            "warning"
        };
        record_event(workspace_root, rs, info_event(None, event_type, message))?;
    }
    Ok(())
}

/// What the board sections of a ticket's prompt are built for: its thread, its parents (their
/// handoffs) and the other tickets in progress right now.
fn ticket_board_context(
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket: &Ticket,
) -> ThreadContext {
    let guard = lock_state(state_lock);
    let dag = &guard.1;
    ThreadContext {
        subject: ticket.id.clone(),
        thread_heading: String::new(),
        parents: ticket
            .depends_on
            .iter()
            .map(|d| (d.clone(), ticket_title(dag, d)))
            .collect(),
        // A ticket that owns its paths cannot collide with the others: no list for it.
        in_progress: dag
            .tickets
            .iter()
            .filter(|t| {
                ticket.owned_paths.is_empty()
                    && t.id != ticket.id
                    && matches!(t.status, TicketStatus::InProgress | TicketStatus::InQa)
            })
            .map(|t| (t.id.clone(), t.title.clone()))
            .collect(),
    }
}

/// A session ID for harnesses that create the session they are given (UUID-shaped, unique per
/// process and call).
fn new_session_id() -> String {
    use std::hash::{Hash, Hasher};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (nanos, std::process::id(), seq, std::thread::current().id()).hash(&mut hasher);
    let high = hasher.finish();
    (seq, nanos, high).hash(&mut hasher);
    let low = hasher.finish();
    format!(
        "{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}",
        (high >> 32) as u32,
        (high >> 16) as u16,
        high & 0xfff,
        (low >> 48) & 0xfff,
        low & 0xffff_ffff_ffff
    )
}

/// True when a failed RESUMED dispatch should be retried as a fresh agent: the harness exited
/// non-zero for a reason that is neither a provider outage nor PRISM's own kill signal. Unknown
/// or expired sessions and harnesses that cannot resume all look like this.
fn resume_failed(workspace_root: &Path, err: &HarnessError) -> bool {
    match err {
        HarnessError::NonZeroExit { exit_code, .. } => {
            !matches!(exit_code, Some(143 | 137))
                && !harness_error_is_provider_unavailable(workspace_root, err)
        }
        _ => false,
    }
}

/// Paths PRISM itself owns or generates inside a worktree; never reported as a ticket's changes.
fn filter_changed_files(paths: impl Iterator<Item = String>) -> Vec<String> {
    const MAX_FILES: usize = 200;
    let mut files: Vec<String> = paths
        .map(|p| p.trim().trim_matches('"').to_string())
        .filter(|p| {
            !p.is_empty()
                && !p.starts_with(".prism/skills/")
                && !p.starts_with(".prism/state/")
                && !p.starts_with(".prism/tmp/")
                && !p.starts_with(".prism/cache/")
                && !p.starts_with(".prism/worktrees/")
                && p != ".prism/tickets-dag.json"
                && p != "node_modules"
                && !p.starts_with("node_modules/")
        })
        .collect();
    files.sort();
    files.dedup();
    files.truncate(MAX_FILES);
    files
}

/// Files a ticket has changed so far, computed by git (never taken from the agent's word): files
/// changed on the ticket branch relative to the integration branch, plus uncommitted changes.
fn changed_files_in_worktree(wt_path: &Path, workspace_root: &Path) -> Vec<String> {
    let integration = detect_git_branch(workspace_root).unwrap_or_else(|_| "master".into());
    let mut paths: Vec<String> = Vec::new();
    if let Ok(out) = run_git_in(
        wt_path,
        &["diff", "--name-only", &format!("{integration}...HEAD")],
    ) {
        paths.extend(out.lines().map(str::to_string));
    }
    if let Ok(out) = run_git_in(
        wt_path,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--untracked-files=all",
        ],
    ) {
        for line in out.lines() {
            // `XY path` or `XY old -> new`
            let Some(rest) = line.get(3..) else {
                continue;
            };
            let path = rest.rsplit(" -> ").next().unwrap_or(rest);
            paths.push(path.to_string());
        }
    }
    filter_changed_files(paths.into_iter())
}

/// Record a deterministic gate result on the board: command, exit code and output tail.
fn post_gate(
    workspace_root: &Path,
    subject: &str,
    state_id: &str,
    gate: &str,
    log: &CommandExecutionLog,
    passed: bool,
    verdict: &str,
) {
    let exit = log_exit_text(workspace_root, log);
    let mut entry = BoardEntry::new(
        subject,
        BoardKind::Gate,
        ORCHESTRATOR_ROLE,
        rec(
            workspace_root,
            "gate_line",
            &[
                (
                    "gate",
                    rec(workspace_root, &format!("gate.{}", key_part(gate)), &[]),
                ),
                ("command", log.command.clone()),
                (
                    "verdict",
                    rec(
                        workspace_root,
                        &format!("gate_verdict.{}", key_part(verdict)),
                        &[],
                    ),
                ),
                ("exit_code", exit),
            ],
        ),
    )
    .state(state_id)
    .meta("outcome", if passed { "passed" } else { "failed" })
    .meta("gate", gate)
    .meta("command", log.command.clone())
    .meta(
        "output_tail",
        tail_output(
            &format!("{}\n{}", log.stdout, log.stderr),
            if passed { 300 } else { 1500 },
        ),
    );
    entry.metadata.insert(
        "exit_code".to_string(),
        log.exit_code
            .map(serde_json::Value::from)
            .unwrap_or(serde_json::Value::Null),
    );
    post_board(workspace_root, entry);
}

/// Validate the provisioning an agent registered with `setup_commands_add` (see
/// [`crate::provisioning`]). Accepted entries wait in the ticket's run state until it merges;
/// refused ones are reported to the agent as a note on its next dispatch and on the board.
fn register_setup_commands(
    workspace_root: &Path,
    ticket: &Ticket,
    ts: &mut TicketRunState,
    state_id: &str,
    entries: &[String],
    wt_path: &Path,
) {
    if entries.is_empty() {
        return;
    }
    let (accepted, rejected) = crate::provisioning::partition(entries, wt_path, workspace_root);
    for entry in &accepted {
        if !ts.setup_commands_add.contains(entry) {
            ts.setup_commands_add.push(entry.clone());
        }
    }
    if rejected.is_empty() {
        return;
    }
    let rows: Vec<crate::prompts::Row> = rejected
        .iter()
        .map(|r| {
            crate::prompts::row([
                ("command", r.command.clone()),
                (
                    "reason",
                    crate::prompts::phrase(
                        workspace_root,
                        "reasons/setup-command-rejected",
                        r.reason,
                        &[],
                    ),
                ),
            ])
        })
        .collect();
    let note = render_note(
        workspace_root,
        "notes/setup-commands-rejected",
        &PromptData::new()
            .set("state.id", state_id.to_string())
            .rows("rejected", rows)
            .set("accepted", accepted.join(", ")),
    );
    ts.pending_resolution_note = Some(match ts.pending_resolution_note.take() {
        Some(existing) if !existing.trim().is_empty() => format!("{existing}\n\n{note}"),
        _ => note,
    });
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket.id.clone(),
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            rec(
                workspace_root,
                "setup_commands_rejected",
                &[
                    ("ticket", ticket.id.clone()),
                    (
                        "commands",
                        rejected
                            .iter()
                            .map(|r| format!("`{}`", r.command))
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                ],
            ),
        )
        .state(state_id.to_string())
        .meta("outcome", "setup_commands_rejected"),
    );
}

/// The ticket merged: the setup commands its agents registered join the plan's `setup_commands`
/// (open worktrees re-run setup at their next merge-in), and the board says so.
fn adopt_registered_setup_commands(
    workspace_root: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ticket: &Ticket,
    ts: &mut TicketRunState,
) {
    let added = std::mem::take(&mut ts.setup_commands_add);
    if added.is_empty() {
        return;
    }
    let mut new_entries = Vec::new();
    {
        let mut guard = lock_state(state_lock);
        for entry in added {
            let plain = crate::cmdspec::command_of(&entry).trim().to_string();
            let known = guard
                .1
                .setup_commands
                .iter()
                .any(|c| crate::cmdspec::command_of(c).trim() == plain);
            if !known {
                guard.1.setup_commands.push(entry.clone());
                new_entries.push(entry);
            }
        }
    }
    if new_entries.is_empty() {
        return;
    }
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket.id.clone(),
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            rec(
                workspace_root,
                "setup_commands_registered",
                &[
                    ("ticket", ticket.id.clone()),
                    (
                        "commands",
                        new_entries
                            .iter()
                            .map(|c| format!("`{c}`"))
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                ],
            ),
        )
        .meta("outcome", "setup_commands_registered")
        .meta("commands", new_entries),
    );
}

/// Make an agent's signal applicable to the ticket's state machine. A target state that does not
/// exist or cannot be reached is dropped (regress: the state's failure route applies; advance: the
/// next state) instead of stopping the run.
fn normalize_signal(sm: &StateMachine, signal: AgentSignal) -> AgentSignal {
    match signal {
        AgentSignal::Advance {
            target_state: Some(target),
            summary,
            notes,
            setup_commands_add,
            same_failure_as_last,
        } => {
            let reachable = sm
                .index_of(&target)
                .map(|idx| sm.can_transition_to(idx))
                .unwrap_or(false);
            AgentSignal::Advance {
                target_state: reachable.then_some(target),
                summary,
                notes,
                setup_commands_add,
                same_failure_as_last,
            }
        }
        AgentSignal::Regress {
            target_state,
            reason,
            notes,
            scope,
        } if !target_state.trim().is_empty() => {
            let reachable = sm
                .index_of(&target_state)
                .map(|idx| idx < sm.current_index && sm.can_transition_to(idx))
                .unwrap_or(false);
            // An unreachable target is dropped: the state's own failure route applies.
            let target_state = if reachable {
                target_state
            } else {
                String::new()
            };
            AgentSignal::Regress {
                target_state,
                reason,
                notes,
                scope,
            }
        }
        other => other,
    }
}

/// Everything one slice prompt is built from.
struct SlicePrompt<'a> {
    /// Workspace whose `.prism/prompts/` templates are read.
    root: &'a Path,
    ticket: &'a Ticket,
    state: &'a StateDefinition,
    agent_spec: Option<&'a str>,
    domain_profile: &'a str,
    /// What the product is and who it is for (`{{project.summary}}`).
    project_summary: &'a str,
    /// One-shot note for this dispatch (regression feedback, gate failure, planner or human guidance).
    resolution_note: Option<&'a str>,
    implement_state_id: &'a str,
    /// False in the first state, where there is nothing to regress to.
    can_regress: bool,
    /// A build step that already ran for this ticket: the agent says whether it hit the same
    /// failure (`same_failure_as_last`).
    is_rework: bool,
    /// The ticket's check commands, one per line in the prompt (see `ticket_check`).
    check: &'a [String],
    /// The states this step may send work back to, one `regress` example each (see
    /// [`regress_targets`]); empty means `implement_state_id`.
    regress_targets: &'a [String],
    /// `[planning].spec_path`, only when the file exists in the worktree.
    spec_path: Option<&'a str>,
    /// Pre-rendered board sections (see [`ticket_thread_block`]).
    thread: &'a str,
    /// The UI guide the step cites (`[design]`; empty for a project without UI).
    design: &'a crate::design::DesignContext,
}

/// Everything the short prompt of a RESUMED session is built from.
struct ResumePrompt<'a> {
    root: &'a Path,
    ticket: &'a Ticket,
    state: &'a StateDefinition,
    resolution_note: Option<&'a str>,
    implement_state_id: &'a str,
    can_regress: bool,
    /// See [`SlicePrompt::is_rework`].
    is_rework: bool,
    /// Pre-rendered board delta (see `render_resume_sections`).
    updates: &'a str,
}

/// The values every per-step template gets about the ticket and the step.
fn step_data(ticket: &Ticket, state: &StateDefinition) -> PromptData {
    PromptData::new()
        .set("ticket.id", ticket.id.clone())
        .set("ticket.title", ticket.title.clone())
        .set("state.id", state.id.clone())
        .set("state.label", state.label.clone())
        .set("role", state.role_key())
}

/// An exit code as text for a message or template: `exit 1`, or `no exit code` when the command
/// produced none (killed by a signal, timed out, could not start).
pub(crate) fn exit_text(code: Option<i32>) -> String {
    code.map(|c| format!("exit {c}"))
        .unwrap_or_else(|| "no exit code".to_string())
}

/// How a command ended, for a message or template: `timed out after 1800 s` (the
/// `command_timed_out` phrase of `board/records.md`) when it ran past its time limit, else the
/// exit code ([`exit_text`]). A timeout is never described as a plain failure.
pub(crate) fn log_exit_text(workspace_root: &Path, log: &CommandExecutionLog) -> String {
    match log.timed_out_after_secs {
        Some(secs) => rec(
            workspace_root,
            "command_timed_out",
            &[("secs", secs.to_string())],
        ),
        None => exit_text(log.exit_code),
    }
}

/// The wording of a board record or stop reason: `board/records.md`, by key.
/// The run's spending cap in millionths of a dollar, when there is one: this run's own override
/// (`prism run --max-usd`) when set, else `[runner] max_run_usd`; `-1` and unset are unlimited.
pub(crate) fn spend_cap_micro(config: &PrismConfig, rs: &RunState) -> Option<u64> {
    // Cost tracking and limits off: nothing limits the run (spend is still recorded).
    if !config.budget_enabled() {
        return None;
    }
    let usd = match rs.max_run_usd_override {
        Some(v) if v.is_finite() && v > 0.0 => Some(v),
        Some(_) => None,
        None => config.runner_config().max_run_usd,
    };
    usd.map(|usd| (usd * 1_000_000.0).round() as u64)
}

/// What the harnesses reported as cost for this run so far, in millionths of a dollar.
pub(crate) fn run_spent_micro(rs: &RunState) -> u64 {
    rs.usage_by_model
        .values()
        .fold(0u64, |sum, u| sum.saturating_add(u.cost_micro_usd))
}

/// Every ticket and milestone is done and acceptance is over: the run completes whatever it cost.
fn run_has_nothing_left(config: &PrismConfig, state: &(RunState, TicketDag)) -> bool {
    state.1.all_tickets_done()
        && state.1.all_milestones_passed()
        && !acceptance::is_open(config, &state.0)
}

/// The cap was reached and nothing is in flight: pause, with the one card that says why.
fn pause_for_spend_cap(
    workspace_root: &Path,
    config: &PrismConfig,
    guard: &mut (RunState, TicketDag),
    cap_micro: u64,
) -> Result<(), RunnerError> {
    let (ref mut rs, ref dag) = *guard;
    let mut pending: Vec<String> = dag
        .tickets
        .iter()
        .filter(|t| !t.status.is_done())
        .map(|t| t.id.clone())
        .collect();
    let more = pending.len().saturating_sub(12);
    pending.truncate(12);
    let mut pending = pending.join(", ");
    if more > 0 {
        pending.push_str(&format!(" and {more} more"));
    }
    if acceptance::is_open(config, rs) {
        if !pending.is_empty() {
            pending.push_str(", ");
        }
        pending.push_str("release acceptance");
    }
    let message = rec(
        workspace_root,
        "spend_cap_reached",
        &[
            ("spent", format!("{:.2}", run_spent_micro(rs) as f64 / 1e6)),
            ("cap", format!("{:.2}", cap_micro as f64 / 1e6)),
            ("pending", pending),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            "run".to_string(),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .meta("outcome", "spend_cap"),
    );
    record_event(workspace_root, rs, info_event(None, "spend_cap", message))?;
    rs.status = RunStatus::Paused;
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs).map(|_| ())
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

fn rec(workspace_root: &Path, key: &str, pairs: &[(&str, String)]) -> String {
    crate::prompts::phrase(workspace_root, "board/records", key, pairs)
}

/// A key part from a fixed token (`must-fail command` -> `must_fail_command`).
fn key_part(token: &str) -> String {
    token
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .split('_')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// A rendered note: one of the `notes/` or `reasons/` templates, without trailing whitespace.
fn render_note(root: &Path, name: &str, data: &PromptData) -> String {
    render_prompt(root, name, data).trim_end().to_string()
}

/// Delta prompt for an agent that continues its earlier session on the ticket: what happened
/// since it last spoke, the state it is in, and the output contract (`slice/resume.md`).
fn build_resume_prompt(p: &ResumePrompt<'_>) -> String {
    crate::prompts::mark_shown("resume");
    if p.is_rework {
        crate::prompts::mark_shown("rework");
    }
    let note = p.resolution_note.map(str::trim).filter(|s| !s.is_empty());
    let data = step_data(p.ticket, p.state)
        .flag(
            "has_updates",
            note.is_some() || !p.updates.trim().is_empty(),
        )
        .opt("note", note)
        .set("updates", p.updates)
        .flag("can_regress", p.can_regress)
        .flag("is_rework", p.is_rework)
        .set("regress_target", p.implement_state_id)
        .set("scratch", crate::scratch::WORKTREE_SCRATCH_REL_DIR);
    render_prompt(p.root, "slice/resume", &data)
}

/// The literal scratch folder path of a subject, for the prompt (Claude Code refuses
/// `$PRISM_SCRATCH` and `${...}` in a command).
fn scratch_path_text(root: &Path, subject: &str) -> String {
    crate::scratch::folder_path(root, subject)
        .display()
        .to_string()
}

/// The earlier agent steps of the flow the current step may `regress` to, in order (milestone
/// steps excluded): the TDD reviewer gets both the test and the code step, the e2e reviewer
/// `implement`, the implementer `make_it_red`.
fn regress_targets(sm: &StateMachine) -> Vec<String> {
    sm.states
        .iter()
        .enumerate()
        .take(sm.current_index)
        .filter(|(idx, s)| {
            sm.can_transition_to(*idx)
                && s.step_kind() == StepKind::Agent
                && !s.is_milestone_scope()
        })
        .map(|(_, s)| s.id.clone())
        .collect()
}

/// The full prompt of a fresh agent step (`slice/frame.md`).
fn build_slice_prompt(p: &SlicePrompt<'_>) -> String {
    let (ticket, state) = (p.ticket, p.state);
    let data = step_data(ticket, state)
        .set("domain_profile", p.domain_profile)
        .set("project.summary", p.project_summary)
        .set("layers", ticket.layers_impacted.join(", "))
        .set("description", ticket.description.trim())
        .list(
            "criteria",
            ticket
                .acceptance_criteria
                .iter()
                .map(|c| c.trim().to_string()),
        )
        .set(
            "owned_paths",
            ticket
                .owned_paths
                .iter()
                .map(|p| format!("`{}`", p.trim()))
                .collect::<Vec<_>>()
                .join(", "),
        )
        .opt("spec_path", p.spec_path)
        // One command per line: agents run each on its own (no shell chaining).
        .list("check", p.check.iter().cloned())
        .list(
            "must_fail_commands",
            state.required_failing_commands.iter().cloned(),
        )
        .flag(
            "visual_check",
            state.is_rework_target() && matches!(p.domain_profile, "ui_ux_app" | "tui_app"),
        )
        .opt(
            "note",
            p.resolution_note.map(str::trim).filter(|s| !s.is_empty()),
        )
        .set("thread", p.thread)
        .opt("agent_spec", p.agent_spec.map(str::trim))
        .flag("can_regress", p.can_regress)
        .flag("is_rework", p.is_rework)
        .list(
            "regress_targets",
            if p.regress_targets.is_empty() {
                vec![p.implement_state_id.to_string()]
            } else {
                p.regress_targets.to_vec()
            },
        )
        .flag("setup", ticket.has_prompt_flag("setup"))
        // A base-fix ticket that may change only test timeouts or configuration.
        .flag("test_change", ticket.has_prompt_flag("test_change"))
        // The red step writes failing tests: it is told when to stop, not to wait for a pass.
        .flag("is_test_author", state.has_role(StateRole::TestAuthor))
        // Reviewers get the review lines of the shared partials, builders the build lines.
        .flag("is_review", state.has_role(StateRole::Qa))
        .set("regress_target", p.implement_state_id)
        // Relative to the worktree the agent works in (see `scratch::worktree_dir`).
        .set("scratch", crate::scratch::WORKTREE_SCRATCH_REL_DIR);
    let data = p.design.apply_reporting(p.root, data);
    let data = crate::nav::apply_prompt_data(p.root, data, ticket.has_prompt_flag("nav"));
    // For retrospectives: the optional inline pieces this prompt showed.
    for (piece, on) in [
        (
            "nav",
            ticket.has_prompt_flag("nav") && crate::nav::configured(p.root).is_enabled(),
        ),
        ("setup", ticket.has_prompt_flag("setup")),
        ("rework", p.is_rework),
    ] {
        if on {
            crate::prompts::mark_shown(piece);
        }
    }
    for flag in ticket
        .prompt_flags
        .iter()
        .filter(|f| f.starts_with("pack:"))
    {
        crate::prompts::mark_shown(flag.trim());
    }
    render_prompt(p.root, "slice/frame", &data)
}

/// The milestone verification prompt (`milestone/verify.md`).
#[allow(clippy::too_many_arguments)]
fn build_milestone_vision_prompt(
    root: &Path,
    milestone: &ReleaseMilestone,
    agent_spec: Option<&str>,
    domain_profile: &str,
    project_summary: &str,
    commit_sha: &str,
    required_commands: &[String],
    spec_path: Option<&str>,
    thread: &str,
    design: &crate::design::DesignContext,
) -> String {
    let data = PromptData::new()
        .set("milestone.id", milestone.id.clone())
        .set("milestone.version", milestone.version.clone())
        .set("milestone.label", milestone.label.clone())
        .set("domain_profile", domain_profile)
        .set("project.summary", project_summary)
        .set("required_tickets", milestone.required_tickets.join(", "))
        .opt("spec_path", spec_path)
        .set("commit_sha", commit_sha)
        .list("required_commands", required_commands.iter().cloned())
        .set("thread", thread)
        .set(
            "scratch",
            scratch_path_text(root, &format!("milestone-{}", milestone.id)),
        )
        // Not a ticket: `shared/rules.md` leaves its worktree-only lines out.
        .set("ticket.id", "")
        .opt("agent_spec", agent_spec.map(str::trim));
    let data = design.apply_reporting(root, data);
    render_prompt(root, "milestone/verify", &data)
}

fn extract_or_estimate_tokens(stdout: &str, prompt: &str) -> usize {
    for line in stdout.lines().rev() {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) {
            if let Some(total) = val
                .get("usage")
                .and_then(|u| u.get("total_tokens"))
                .and_then(|t| t.as_u64())
                .or_else(|| val.get("tokens").and_then(|t| t.as_u64()))
            {
                return total as usize;
            }
        }
    }
    // Deterministic fallback estimate (~4 chars per token)
    ((prompt.len() + stdout.len()) / 4).max(128)
}

fn detect_git_branch(repo_root: &Path) -> Result<String, RunnerError> {
    crate::gitread::current_branch(repo_root).map_err(|stderr| RunnerError::Git {
        command: "git rev-parse --abbrev-ref HEAD".into(),
        stderr,
    })
}

/// Runs the `git` command line. Reads that libgit2 answers identically (branch, HEAD, status,
/// MERGE_HEAD) live in `gitread`; what stays here is commits, merges, resets, checkouts and
/// worktree/branch writes, where the user's hooks, merge drivers and `.gitattributes` must apply,
/// plus diff and log queries whose output format PRISM parses.
fn run_git_in(dir: &Path, args: &[&str]) -> Result<String, RunnerError> {
    let output = crate::process_util::command("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| RunnerError::Git {
            command: format!("git {}", args.join(" ")),
            stderr: e.to_string(),
        })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let combined = match (stderr.is_empty(), stdout.is_empty()) {
            (false, false) => format!("{stderr}\n{stdout}"),
            (false, true) => stderr,
            (true, false) => stdout,
            (true, true) => exit_text(output.status.code()),
        };
        Err(RunnerError::Git {
            command: format!("git {}", args.join(" ")),
            stderr: combined,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn many_refusals_of_one_step_become_one_short_list() {
        let denials: Vec<String> = (1..=8)
            .map(|i| format!("cmd{i} {}", "x ".repeat(200)))
            .collect();
        let list = super::denial_list(&denials);
        assert!(list.contains("cmd1 x"), "{list}");
        assert!(list.contains("cmd5"), "{list}");
        assert!(!list.contains("cmd6"), "{list}");
        assert!(list.ends_with("and 3 more"), "{list}");
        assert!(list.len() < 1_000, "terse: {}", list.len());
        assert_eq!(
            super::denial_list(&["git  status\n--short".into()]),
            "git status --short"
        );
    }

    use super::*;

    #[test]
    fn slice_prompt_lists_acceptance_criteria_and_owned_paths() {
        let ticket = Ticket {
            scope: None,
            flow: None,
            domain: None,
            prompt_flags: Vec::new(),
            id: "T01".into(),
            title: "Open a file".into(),
            description: "Opens a text file".into(),
            status: TicketStatus::Queued,
            depends_on: vec![],
            layers_impacted: vec!["UI".into()],
            implementation_state: "implement".into(),
            model_assignment: crate::dag::ModelAssignment {
                model: "m".into(),
                rationale: String::new(),
                user_override: false,
                context_tokens: 0,
            },
            worktree_branch: None,
            milestone_id: None,
            assignee: Default::default(),
            acceptance_criteria: vec![
                "Running the tool on a file prints its line count".into(),
                "A missing file prints an error and exits 2".into(),
            ],
            owned_paths: vec!["src/main.pl".into(), "t/".into()],
            gate_commands: Vec::new(),
            requires: Vec::new(),
            kind: Default::default(),
            integrates: Vec::new(),
        };
        let machine =
            StateMachine::default_implementation_for(crate::state_machine::TestStrategy::E2eOnly);
        let prompt_root = crate::test_tmp::registered(format!(
            "prism-prompt-unit-{}-{}",
            std::process::id(),
            now_epoch_secs()
        ));
        std::fs::create_dir_all(&prompt_root).unwrap();
        let render = |ticket: &Ticket| {
            build_slice_prompt(&SlicePrompt {
                root: &prompt_root,
                ticket,
                state: &machine.states[0],
                agent_spec: None,
                domain_profile: "cli_script",
                project_summary: "A command-line tool that counts the lines of text files. It is for developers and sysadmins who want quick answers in a terminal.",
                resolution_note: None,
                implement_state_id: "implement",
                can_regress: false,
                is_rework: false,
                check: &[],
                regress_targets: &[],
                spec_path: None,
                thread: "",
                design: &crate::design::DesignContext::none(),
            })
        };
        let prompt = render(&ticket);
        assert!(prompt.contains("Acceptance criteria"), "{prompt}");
        assert!(prompt.contains("1. Running the tool on a file prints its line count"));
        assert!(prompt.contains("2. A missing file prints an error and exits 2"));
        assert!(prompt.contains("Change only `src/main.pl`, `t/`:"));

        let mut bare = ticket.clone();
        bare.acceptance_criteria.clear();
        bare.owned_paths.clear();
        let prompt = render(&bare);
        assert!(!prompt.contains("Acceptance criteria"));
        assert!(!prompt.contains("Change only"));
    }

    fn fixture_ticket() -> Ticket {
        Ticket {
            scope: None,
            flow: None,
            domain: None,
            prompt_flags: Vec::new(),
            id: "T01".into(),
            title: "Open a file".into(),
            description: "Opens a text file and prints its line count".into(),
            status: TicketStatus::Queued,
            depends_on: vec![],
            layers_impacted: vec!["CLI".into()],
            implementation_state: "implement".into(),
            model_assignment: crate::dag::ModelAssignment {
                model: "m".into(),
                rationale: String::new(),
                user_override: false,
                context_tokens: 0,
            },
            worktree_branch: None,
            milestone_id: None,
            assignee: Default::default(),
            acceptance_criteria: vec![
                "Running the tool on a file prints its line count".into(),
                "A missing file prints an error and exits 2".into(),
            ],
            owned_paths: vec!["src/main.pl".into(), "t/".into()],
            gate_commands: Vec::new(),
            requires: Vec::new(),
            kind: Default::default(),
            integrates: Vec::new(),
        }
    }

    #[test]
    fn the_slice_prompt_tells_agents_about_prism_nav_only_when_the_ticket_is_flagged_and_navigation_is_on(
    ) {
        let plain = fixture_ticket();
        let mut flagged = fixture_ticket();
        flagged.prompt_flags = vec!["nav".into()];
        let machine =
            StateMachine::default_implementation_for(crate::state_machine::TestStrategy::E2eOnly);
        let render = |ticket: &Ticket, config: Option<&str>| {
            let root = crate::test_tmp::registered(format!(
                "prism-nav-prompt-{}-{}",
                std::process::id(),
                now_epoch_secs()
            ));
            std::fs::create_dir_all(&root).unwrap();
            if let Some(text) = config {
                std::fs::write(root.join("prism.config.toml"), text).unwrap();
            }
            build_slice_prompt(&SlicePrompt {
                root: &root,
                ticket,
                state: &machine.states[0],
                agent_spec: None,
                domain_profile: "cli_script",
                project_summary: "A tool.",
                resolution_note: None,
                implement_state_id: "implement",
                can_regress: false,
                is_rework: false,
                check: &[],
                regress_targets: &[],
                spec_path: None,
                thread: "",
                design: &crate::design::DesignContext::none(),
            })
        };
        let on = render(&flagged, None);
        assert!(
            on.contains("nav def <name>") && on.contains("nav refs <name>"),
            "{on}"
        );
        assert!(!on.contains("{{"), "no placeholder is left: {on}");
        assert!(render(&flagged, Some("[nav]\nenabled = true\n")).contains("nav def <name>"));
        // Off by default: only the planner's `nav` flag turns it on, and config can veto it.
        for off in [
            render(&plain, None),
            render(&flagged, Some("[nav]\nenabled = false\n")),
        ] {
            assert!(!off.contains("nav def"), "{off}");
        }
    }

    #[test]
    fn fresh_prompts_use_the_five_labelled_sections_in_order_with_the_role_first() {
        let ticket = fixture_ticket();
        let machine =
            StateMachine::default_implementation_for(crate::state_machine::TestStrategy::E2eOnly);
        let root = crate::test_tmp::registered(format!("prism-sections-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for (idx, can_regress) in [(0usize, false), (1usize, true)] {
            let mut state = machine.states[idx].clone();
            state.required_commands = vec!["cargo test".into()];
            let spec = load_agent_spec(&root, &state);
            let prompt = build_slice_prompt(&SlicePrompt {
                root: &root,
                ticket: &ticket,
                state: &state,
                agent_spec: spec.as_deref(),
                domain_profile: "cli_script",
                project_summary: "A command-line tool that counts the lines of text files.",
                resolution_note: None,
                implement_state_id: "implement",
                can_regress,
                is_rework: false,
                check: &state.required_commands,
                regress_targets: &[],
                spec_path: Some("docs/spec.md"),
                thread: "",
                design: &crate::design::DesignContext::none(),
            });
            assert!(prompt.starts_with("role:\nYou are "), "{prompt}");
            let positions: Vec<usize> = [
                "\nintent_and_context:\n",
                "\ntask:\n",
                "\nguardrails:\n",
                "\noutput_format:\n",
            ]
            .iter()
            .map(|label| {
                prompt
                    .find(label)
                    .unwrap_or_else(|| panic!("{label}\n{prompt}"))
            })
            .collect();
            assert!(positions.windows(2).all(|w| w[0] < w[1]), "{prompt}");
            assert!(prompt.contains("Product: A command-line tool that counts"));
            assert!(prompt.contains("Nobody will answer questions"));
            assert!(!prompt.contains("<task>"), "labels, not XML tags: {prompt}");
            assert_eq!(prompt.contains("\"regress\""), can_regress, "{prompt}");
        }
    }

    fn config_with_states(ids: &[&str]) -> PrismConfig {
        let states: String = ids
            .iter()
            .map(|id| {
                format!(
                    "[[state_machines.implementation.states]]\nid = \"{id}\"\nlabel = \"{id}\"\nrequired_commands = [\"check-{id}\"]\n\n"
                )
            })
            .collect();
        toml::from_str(&format!(
            r#"
[harness]
active = "opencode"

[planning]
default_model = "m"
default_execution_model = "m"
ui_default_profile = "p"

[context_limits]
default = 1000

[git]
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = []
orthogonal_gantt_connectors = true

[state_machines.planning]
policy = "back_any_forward_one"
states = []

[state_machines.implementation]
policy = "to_any"

{states}"#
        ))
        .expect("test config parses")
    }

    #[test]
    fn refresh_keeps_current_state_by_id_and_falls_back_to_nearest_index() {
        // Same IDs, new definitions: position kept by ID even though the order changed.
        let mut sm = StateMachine::default_implementation();
        sm.current_index = sm.index_of("perform_qa").unwrap();
        sm.history.push(crate::state_machine::TransitionRecord {
            from_state: "make_it_green".into(),
            to_state: "perform_qa".into(),
            reason: "kept".into(),
            escalated: false,
        });
        let reordered = config_with_states(&["perform_qa", "make_it_red", "make_it_green"]);
        refresh_state_machine_from_config(&mut sm, &reordered, None);
        assert_eq!(sm.current_state().id, "perform_qa");
        assert_eq!(sm.current_index, 0);
        assert_eq!(
            sm.current_state().required_commands,
            vec!["check-perform_qa"]
        );
        assert_eq!(sm.policy, crate::state_machine::TransitionPolicy::ToAny);
        assert_eq!(sm.history.len(), 1, "history is preserved");

        // Current ID no longer exists: nearest valid index (clamped to the new length).
        let mut sm = StateMachine::default_implementation();
        sm.current_index = 3;
        refresh_state_machine_from_config(&mut sm, &config_with_states(&["a", "b"]), None);
        assert_eq!(sm.current_index, 1);
        assert_eq!(sm.current_state().id, "b");

        let mut sm = StateMachine::default_implementation();
        sm.current_index = 1;
        refresh_state_machine_from_config(&mut sm, &config_with_states(&["a", "b", "c"]), None);
        assert_eq!(sm.current_state().id, "b");
    }

    #[test]
    fn provider_unavailable_markers_match_case_insensitively() {
        for text in [
            "API Error: 429 Too Many Requests",
            "Rate Limit reached for requests",
            "{\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\"}}",
            "Claude AI usage limit reached",
            "You exceeded your current QUOTA",
            "OAuth token has expired",
            "authentication_error: invalid x-api-key",
        ] {
            assert!(is_provider_unavailable(text), "should match: {text}");
        }
        for text in ["test failed: expected 4 got 5", "command not found", ""] {
            assert!(!is_provider_unavailable(text), "should not match: {text}");
        }
        let root = crate::test_tmp::registered(format!("prism-provider-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        assert!(harness_error_is_provider_unavailable(
            &root,
            &HarnessError::NonZeroExit {
                binary: "claude".into(),
                exit_code: Some(1),
                stdout: "rate_limit_error".into(),
                stderr: String::new(),
            }
        ));
        assert!(!harness_error_is_provider_unavailable(
            &root,
            &HarnessError::MissingSignal {
                stdout: "429".into(),
            }
        ));
    }

    /// Item 12 of the polish-run notes: a person answered while the planner was working. The
    /// late result is dropped (and says so) instead of leaving a stale `needs_human`.
    #[test]
    fn a_planner_result_for_a_subject_that_was_resolved_meanwhile_is_discarded() {
        let root = crate::test_tmp::registered(format!(
            "prism-discard-unit-{}-{}",
            std::process::id(),
            now_epoch_secs()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut rs: RunState = serde_json::from_value(serde_json::json!({
            "run_id": "r", "status": "running", "dag_path": "d", "domain_profile": "cli_script",
            "max_parallel": 1, "integration_branch": "main", "started_at_epoch_secs": 0,
            "updated_at_epoch_secs": 0, "pause_requested": false, "tickets": {}
        }))
        .unwrap();
        let dag: TicketDag = serde_json::from_value(serde_json::json!({
            "project_id": "p", "project_name": "p", "architectural_layers": ["Core"],
            "output_layers": ["Core"], "tickets": []
        }))
        .unwrap();
        // No blocked ticket is left for the subject: the answer arrived first.
        let subject = PlanSubject::Ticket("T112".into());
        rs.planner_feedback.insert("T112".into(), "old".into());
        let discarded = discard_if_resolved(&root, &mut rs, &dag, &subject, "m").unwrap();
        assert!(discarded);
        assert!(rs.needs_human.is_empty() && rs.planner_feedback.is_empty());
        assert!(
            rs.events
                .iter()
                .any(|e| e.message.contains("discarded") && e.ticket_id.as_deref() == Some("T112")),
            "{:#?}",
            rs.events
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Gate commands are listed one per line, never chained with `&&` (agents copy them and the
    /// allowlist refuses chains); `same_failure_as_last` is asked for on rework rounds only.
    #[test]
    fn check_commands_are_one_per_line_and_same_failure_is_asked_on_rework_only() {
        let root = crate::test_tmp::registered(format!("prism-check-lines-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let ticket = fixture_ticket();
        let machine =
            StateMachine::default_implementation_for(crate::state_machine::TestStrategy::Tdd);
        let render = |idx: usize, is_rework: bool| {
            let mut state = machine.states[idx].clone();
            state.required_commands = vec!["cargo build".into(), "cargo test".into()];
            state.required_failing_commands =
                vec!["cargo test red".into(), "cargo test red2".into()];
            build_slice_prompt(&SlicePrompt {
                root: &root,
                ticket: &ticket,
                state: &state,
                agent_spec: None,
                domain_profile: "cli_script",
                project_summary: "A tool.",
                resolution_note: None,
                implement_state_id: "make_it_red",
                can_regress: idx > 0,
                is_rework,
                check: &state.required_commands,
                regress_targets: &[],
                spec_path: None,
                thread: "",
                design: &crate::design::DesignContext::none(),
            })
        };
        for (idx, rework) in [(0, false), (1, true)] {
            let prompt = render(idx, rework);
            assert!(!prompt.contains(" && "), "{prompt}");
            for cmd in [
                "cargo build",
                "cargo test",
                "cargo test red",
                "cargo test red2",
            ] {
                assert!(
                    prompt.lines().any(|l| l.trim().trim_matches('`') == cmd),
                    "{cmd} is not on a line of its own: {prompt}"
                );
            }
        }
        assert!(!render(1, false).contains("same_failure_as_last"));
        assert!(render(1, true).contains("\"same_failure_as_last\": false}"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A dispatch records which optional prompt pieces it showed (for retrospectives).
    #[test]
    fn a_dispatch_records_the_optional_pieces_its_prompt_showed() {
        let root = crate::test_tmp::registered(format!("prism-shown-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut ticket = fixture_ticket();
        ticket.prompt_flags = vec!["setup".into(), "pack:sv".into()];
        let machine =
            StateMachine::default_implementation_for(crate::state_machine::TestStrategy::E2eOnly);
        crate::prompts::begin_read_log();
        let prompt = build_slice_prompt(&SlicePrompt {
            root: &root,
            ticket: &ticket,
            state: &machine.states[0],
            agent_spec: None,
            domain_profile: "cli_script",
            project_summary: "A tool.",
            resolution_note: None,
            implement_state_id: "implement",
            can_regress: false,
            is_rework: true,
            check: &[],
            regress_targets: &[],
            spec_path: None,
            thread: "",
            design: &crate::design::DesignContext::none(),
        });
        assert!(prompt.contains("setup_commands_add"), "{prompt}");
        assert_eq!(
            crate::prompts::shown(),
            vec!["pack:sv".to_string(), "rework".into(), "setup".into()]
        );
        crate::prompts::begin_read_log();
        assert!(crate::prompts::shown().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Renders every role's prompt for one small fixture ticket and reports its size. The caps
    /// keep PRISM's own text per dispatch small: it is re-sent on every turn.
    /// `cargo test -p prism-core prompt_budget -- --nocapture` prints the table.
    #[test]
    fn prompt_budget_per_role() {
        let root = crate::test_tmp::registered(format!("prism-budget-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let ticket = fixture_ticket();
        let summary = "A command-line tool that counts the lines of text files.";
        let e2e =
            StateMachine::default_implementation_for(crate::state_machine::TestStrategy::E2eOnly);
        let tdd = StateMachine::default_implementation_for(crate::state_machine::TestStrategy::Tdd);
        let spec =
            |file: &str| crate::prompts::read_agent_spec(&root, &format!(".prism/agents/{file}"));
        let words = |text: &str| text.split_whitespace().count();
        let mut rows: Vec<(&str, String)> = Vec::new();
        let gate: Vec<String> = vec!["cargo clippy -- -D warnings".into(), "cargo test".into()];
        // As at dispatch: the regress examples name the flow's real earlier steps.
        let slice = |machine: &StateMachine, idx: usize, file: &str| {
            let mut sm = machine.clone();
            sm.current_index = idx;
            let targets = regress_targets(&sm);
            let can_regress = !targets.is_empty();
            let state = &machine.states[idx];
            let mut state = state.clone();
            if state.has_role(StateRole::Qa) {
                state.required_commands = gate.clone();
            }
            // As at dispatch: every step but the test author's shows the ticket's check.
            let check: Vec<String> = if state.has_role(StateRole::TestAuthor) {
                Vec::new()
            } else {
                gate.clone()
            };
            let agent_spec = spec(file);
            build_slice_prompt(&SlicePrompt {
                root: &root,
                ticket: &ticket,
                state: &state,
                agent_spec: agent_spec.as_deref(),
                domain_profile: "cli_script",
                project_summary: summary,
                resolution_note: None,
                implement_state_id: targets.last().map(String::as_str).unwrap_or("implement"),
                can_regress,
                is_rework: false,
                check: &check,
                regress_targets: &targets,
                spec_path: None,
                thread: "",
                design: &crate::design::DesignContext::none(),
            })
        };
        let builder = slice(&e2e, 0, "e2e-implementer.md");
        rows.push(("builder e2e (implement)", String::from(&*builder)));
        rows.push((
            "tdd author (make_it_red)",
            String::from(&*slice(&tdd, 0, "tdd-author.md")),
        ));
        rows.push((
            "tdd implementer (make_it_green)",
            String::from(&*slice(&tdd, 1, "implementer.md")),
        ));
        let reviewer = slice(&e2e, 1, "e2e-qa-reviewer.md");
        rows.push(("reviewer e2e (perform_qa)", String::from(&*reviewer)));
        rows.push((
            "reviewer tdd (perform_qa)",
            String::from(&*slice(&tdd, 2, "qa-style-reviewer.md")),
        ));
        let resume = build_resume_prompt(&ResumePrompt {
            root: &root,
            ticket: &ticket,
            state: &e2e.states[0],
            resolution_note: None,
            implement_state_id: "implement",
            can_regress: false,
            is_rework: false,
            updates: "",
        });
        rows.push(("resume (implement)", String::from(&*resume)));
        let resume_qa = build_resume_prompt(&ResumePrompt {
            root: &root,
            ticket: &ticket,
            state: &e2e.states[1],
            resolution_note: None,
            implement_state_id: "implement",
            can_regress: true,
            is_rework: false,
            updates: "",
        });
        rows.push(("resume (perform_qa)", String::from(&*resume_qa)));
        let milestone = ReleaseMilestone {
            id: "m1".into(),
            version: "0.1.0".into(),
            label: "First release".into(),
            required_tickets: vec!["T01".into()],
            ..serde_json::from_str(
                r#"{"id":"m1","version":"0.1.0","label":"x","required_tickets":[]}"#,
            )
            .unwrap()
        };
        let vision_spec = spec("vision-e2e.md");
        let verify = build_milestone_vision_prompt(
            &root,
            &milestone,
            vision_spec.as_deref(),
            "cli_script",
            summary,
            "abc1234",
            &["cargo test".to_string()],
            None,
            "",
            &crate::design::DesignContext::none(),
        );
        rows.push(("milestone verify", String::from(&*verify)));
        let dag: TicketDag = serde_json::from_value(serde_json::json!({
            "project_id": "p", "project_name": "p", "project_summary": summary,
            "architectural_layers": ["Core", "CLI"], "output_layers": ["CLI"],
            "tickets": [ticket], "milestones": []
        }))
        .unwrap();
        for (label, subject, kind) in [
            (
                "planner (ticket)",
                crate::planner::PlanSubject::Ticket("T01".into()),
                "rework_loop",
            ),
            (
                "planner (base, restricted)",
                crate::planner::PlanSubject::Base("cargo test".into()),
                "base_broken",
            ),
        ] {
            let text = crate::planner::build_planner_prompt(&crate::planner::PlannerPromptInput {
                workspace_root: &root,
                subject: &subject,
                subject_title: "Open a file".into(),
                kind: kind.into(),
                reason: "QA sent it back three times.".into(),
                description: Some("Opens a text file".into()),
                current_state: Some("implement".into()),
                gate_output: String::new(),
                thread: String::new(),
                dag: &dag,
                state_ids: vec!["implement".into(), "perform_qa".into()],
                attempt: 1,
                max_attempts: 3,
                previous_error: None,
                rejected_plan: None,
                signature: None,
                design: crate::design::DesignContext::none(),
            });
            rows.push((label, String::from(&*text)));
        }
        // The regress examples name the flow's real steps, and the red step is not told to stop
        // at a passing check (it has none).
        let text_of = |label: &str| rows.iter().find(|(l, _)| *l == label).unwrap().1.clone();
        let tdd_review = text_of("reviewer tdd (perform_qa)");
        for target in ["make_it_red", "make_it_green"] {
            assert!(
                tdd_review.contains(&format!("\"target_state\": \"{target}\"")),
                "{tdd_review}"
            );
        }
        assert!(text_of("tdd implementer (make_it_green)")
            .contains("\"target_state\": \"make_it_red\""));
        assert!(!text_of("tdd author (make_it_red)").contains("check passes"));
        assert!(text_of("tdd author (make_it_red)").contains("fails for the right reason, stop"));
        assert!(text_of("builder e2e (implement)").contains("When the check passes"));
        let print = std::env::var_os("PRISM_PRINT_PROMPTS").is_some();
        // Static estimate: words x 1.33. Targets (council, 2026-12-04): builder ~350, reviewer
        // ~450, resume ~120, milestone verify ~350, planner intervention ~600. The caps add the
        // fixture ticket's own text and the role files' first-principles lines (smallest change,
        // reuse, errors, secrets; behaviour tests; correctness and security review).
        let cap = |label: &str| -> usize {
            match label {
                l if l.starts_with("builder") || l.starts_with("tdd") => 500,
                l if l.starts_with("reviewer") => 470,
                l if l.starts_with("resume") => 80,
                "milestone verify" => 365,
                _ => 670,
            }
        };
        for (label, text) in &rows {
            let w = words(text);
            let tokens = (w as f64 * 1.33).round() as usize;
            println!("PROMPT-BUDGET {label}: {w} words, ~{tokens} tokens");
            if print {
                println!("----- {label}\n{text}\n-----");
            }
            assert!(
                !text.contains("{{"),
                "{label}: a placeholder is left:\n{text}"
            );
            assert!(
                tokens <= cap(label),
                "{label}: ~{tokens} tokens is over its cap of {}:\n{text}",
                cap(label)
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
