use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Identifies which of PRISM's two workflow state machines is executing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineKind {
    Planning,
    Implementation,
}

/// Configurable transition rules per state machine.
/// Programmatic Rust core enforces these strictly; agents cannot bypass gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionPolicy {
    /// Recommended default: advance strictly one step forward (enforcing TDD/QA gates),
    /// or regress to any earlier state to fix root causes without stepping back one-by-one.
    #[default]
    BackAnyForwardOne,
    /// Strict linear stepping: only +1 forward or -1 backward.
    NextPreviousOnly,
    /// Unrestricted graph: any state can transition directly to any other state.
    ToAny,
}

impl std::fmt::Display for TransitionPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransitionPolicy::BackAnyForwardOne => f.write_str("back_any_forward_one"),
            TransitionPolicy::NextPreviousOnly => f.write_str("next_previous_only"),
            TransitionPolicy::ToAny => f.write_str("to_any"),
        }
    }
}

/// What a state does when a ticket reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// An agent is dispatched and answers with a signal.
    Agent,
    /// PRISM runs the state's `required_commands` / `required_failing_commands` itself, with no
    /// agent: all pass -> advance, otherwise the ticket is routed per `on_fail`.
    Commands,
    /// The ticket parks until a human approves or rejects it (`prism ticket approve|reject`).
    HumanGate,
}

impl StepKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            StepKind::Agent => "agent",
            StepKind::Commands => "commands",
            StepKind::HumanGate => "human_gate",
        }
    }
}

/// Whether a state runs for every ticket or once per milestone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateScope {
    Ticket,
    /// Runs once per milestone in a detached checkout of the integration branch, never per ticket.
    Milestone,
}

/// Who takes over when a state has failed `max_rounds` times for one ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnExhausted {
    /// The autonomous planner re-scopes the ticket (escalation kind `rework_loop`).
    #[default]
    Planner,
    /// The ticket blocks for a human (escalation kind `rounds_exhausted`).
    Human,
}

/// Definition of a single state (loaded from prism.config.toml).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateDefinition {
    /// Unique identifier (e.g., "discovery", "make_it_red", "perform_qa").
    pub id: String,
    /// Human-readable label shown in UI tabular/diagram views.
    pub label: String,
    /// Path to the user-editable Markdown agent specification (e.g., ".prism/agents/qa-style-reviewer.md").
    /// Without one (and without an explicit `kind`) the state is a human approval gate.
    #[serde(default)]
    pub agent_spec: Option<String>,
    /// Optional deterministic commands (tests/linters) Rust must execute before allowing forward transition.
    #[serde(default, deserialize_with = "crate::cmdspec::de_commands")]
    pub required_commands: Vec<String>,
    /// Optional model alias/ID that runs this state instead of the ticket's assigned model
    /// (e.g. `"planning"` so a stronger model gatekeeps `perform_qa` while the ticket's model implements).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Free-form role name. It selects the `[roles.<role>]` agent, keys sessions and usage, and (for
    /// the four legacy names) supplies the defaults of the capability flags below. When absent it
    /// defaults from the four legacy IDs (see [`StateRole::from_legacy_id`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<StateRole>,
    /// Commands Rust runs before accepting an `Advance` out of this state that must exit NON-zero
    /// (used on the test-author state to prove the new tests really fail before implementation).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::cmdspec::de_commands"
    )]
    pub required_failing_commands: Vec<String>,
    /// `agent` | `commands` | `human_gate`. Default: `agent` when `agent_spec` is set, else
    /// `human_gate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<StepKind>,
    /// Merge conflicts, merge-gate failures and review failures send the ticket here by default.
    /// Default: true for role `implement`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rework_target: Option<bool>,
    /// This state's `required_commands` are the default merge gate, and passing it triggers the
    /// merge. Default: true for role `qa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_gate: Option<bool>,
    /// `ticket` (default) or `milestone` (default for role `milestone_e2e`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<StateScope>,
    /// Session reuse applies to this state. Default: true for roles `implement`, `qa`,
    /// `test_author`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumable: Option<bool>,
    /// State a failure of this one (agent `regress`, failed commands step, human rejection) sends
    /// the ticket to. Default: the nearest earlier `rework_target`. A target that comes LATER in
    /// the list is a repair step: it is skipped on the way forward, runs only when this state
    /// fails, and its `advance` returns the ticket to this state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_fail: Option<String>,
    /// Times this state may fail for one ticket before it escalates per `on_exhausted`. Default:
    /// `[runner].max_qa_rounds` for role `qa`, unlimited otherwise. 0 = unlimited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rounds: Option<u32>,
    /// `planner` (default) or `human`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_exhausted: Option<OnExhausted>,
    /// For a human gate: what the approver is asked to check (shown with the approval request).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Domain expert that runs this state, e.g. `sv.rtl_author`. It resolves to the
    /// `[roles."<expert>"]` entry when one exists and otherwise to the base role's, so a state
    /// keeps its legacy role (`implement`, `qa`, ...) and every special case that hangs on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expert: Option<String>,
    /// Time limit in seconds for each command of this state, replacing
    /// `[runner].command_timeout_secs` (long smoke, formal and simulation steps). A command that
    /// carries its own limit keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// A commands step: the add-on pack digest that reads the commands' output. Its findings and
    /// a summary of at most 40 lines replace the raw log in the agent's next prompt. It can only
    /// make the step stricter: a non-zero exit always fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<DigestRef>,
    /// A human gate: a file (workspace-relative; `{ticket}` is the ticket id) shown above the
    /// gate's buttons. With a `digest` of kind `brief` the pack adds its estimates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
}

/// Names a pack's digest: `digest = { pack = "sv", kind = "log" }`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestRef {
    pub pack: String,
    /// `log` (default), `evidence` or `brief`.
    #[serde(default = "default_digest_kind")]
    pub kind: String,
}

fn default_digest_kind() -> String {
    "log".to_string()
}

/// Role a state plays in the implementation state machine: any string. The four legacy names
/// have their own variants because they carry default capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StateRole {
    /// Writes the failing tests first (legacy ID `make_it_red`).
    TestAuthor,
    /// Implements the slice; default rework target (legacy ID `make_it_green`).
    Implement,
    /// Reviews and gates the slice before merge; default merge gate (legacy ID `perform_qa`).
    Qa,
    /// Milestone-only end-to-end verification, never run per slice (legacy ID `vision_e2e`).
    MilestoneE2e,
    /// Implements an integration slice (wires finished components into the shell). Optional: it
    /// uses the implement agent unless `[roles.integrate]` says otherwise.
    Integrate,
    /// Any other role name.
    Custom(String),
}

impl StateRole {
    pub fn as_str(&self) -> &str {
        match self {
            StateRole::TestAuthor => "test_author",
            StateRole::Implement => "implement",
            StateRole::Qa => "qa",
            StateRole::MilestoneE2e => "milestone_e2e",
            StateRole::Integrate => "integrate",
            StateRole::Custom(name) => name.as_str(),
        }
    }

    /// Role for a name: one of the four legacy variants, else [`StateRole::Custom`].
    pub fn from_name(name: &str) -> Self {
        match name.trim() {
            "test_author" => StateRole::TestAuthor,
            "implement" => StateRole::Implement,
            "qa" => StateRole::Qa,
            "milestone_e2e" => StateRole::MilestoneE2e,
            "integrate" => StateRole::Integrate,
            other => StateRole::Custom(other.to_string()),
        }
    }

    /// Default role for the four built-in state IDs, so existing configs keep working unchanged.
    pub fn from_legacy_id(state_id: &str) -> Option<Self> {
        match state_id {
            "make_it_red" => Some(StateRole::TestAuthor),
            "make_it_green" => Some(StateRole::Implement),
            "perform_qa" => Some(StateRole::Qa),
            "vision_e2e" => Some(StateRole::MilestoneE2e),
            _ => None,
        }
    }
}

impl std::fmt::Display for StateRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for StateRole {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for StateRole {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        if name.trim().is_empty() {
            return Err(serde::de::Error::custom("a state role must not be empty"));
        }
        Ok(StateRole::from_name(&name))
    }
}

impl StateDefinition {
    /// An agent state with every optional key at its default.
    pub fn agent(id: &str, label: &str, agent_spec: &str) -> Self {
        Self {
            id: id.to_string(),
            label: label.to_string(),
            agent_spec: Some(agent_spec.to_string()),
            ..Self::default()
        }
    }

    /// Explicit `role`, else the default derived from a legacy state ID.
    pub fn effective_role(&self) -> Option<StateRole> {
        self.role
            .clone()
            .or_else(|| StateRole::from_legacy_id(&self.id))
    }

    pub fn has_role(&self, role: StateRole) -> bool {
        self.effective_role() == Some(role)
    }

    /// Role name used for `[roles]`, sessions, usage and board authorship (`other` without a role).
    pub fn role_key(&self) -> String {
        self.effective_role()
            .map(|r| r.as_str().to_string())
            .unwrap_or_else(|| "other".to_string())
    }

    /// Explicit `kind`, else `agent` when an agent spec is set, else `human_gate`.
    pub fn step_kind(&self) -> StepKind {
        self.kind.unwrap_or(if self.agent_spec.is_some() {
            StepKind::Agent
        } else {
            StepKind::HumanGate
        })
    }

    pub fn is_rework_target(&self) -> bool {
        self.rework_target
            .unwrap_or_else(|| self.has_role(StateRole::Implement))
    }

    pub fn is_merge_gate(&self) -> bool {
        self.merge_gate
            .unwrap_or_else(|| self.has_role(StateRole::Qa))
    }

    pub fn effective_scope(&self) -> StateScope {
        self.scope
            .unwrap_or(if self.has_role(StateRole::MilestoneE2e) {
                StateScope::Milestone
            } else {
                StateScope::Ticket
            })
    }

    /// This state with `timeout_secs` written onto every command that has no limit of its own.
    pub fn with_state_timeout(mut self) -> Self {
        let Some(secs) = self.timeout_secs.filter(|s| *s > 0) else {
            return self;
        };
        let apply = |entry: &String| match crate::cmdspec::parse(entry) {
            (None, command) => crate::cmdspec::encode_with(
                command,
                Some(secs),
                crate::cmdspec::is_flagged_heavy(entry),
            ),
            _ => entry.clone(),
        };
        self.required_commands = self.required_commands.iter().map(apply).collect();
        self.required_failing_commands = self.required_failing_commands.iter().map(apply).collect();
        self
    }

    pub fn is_milestone_scope(&self) -> bool {
        self.effective_scope() == StateScope::Milestone
    }

    pub fn is_resumable(&self) -> bool {
        self.resumable.unwrap_or_else(|| {
            matches!(
                self.effective_role(),
                Some(
                    StateRole::Implement
                        | StateRole::Integrate
                        | StateRole::Qa
                        | StateRole::TestAuthor
                )
            )
        })
    }

    /// Failures allowed before escalation (0 = unlimited). `legacy_qa_rounds` is
    /// `[runner].max_qa_rounds`, the default for the legacy `qa` role.
    pub fn effective_max_rounds(&self, legacy_qa_rounds: u32) -> u32 {
        self.max_rounds.unwrap_or(if self.has_role(StateRole::Qa) {
            legacy_qa_rounds
        } else {
            0
        })
    }

    pub fn effective_on_exhausted(&self) -> OnExhausted {
        self.on_exhausted.unwrap_or_default()
    }

    /// A human label for prompts and messages: the label, else the ID.
    pub fn display_label(&self) -> &str {
        let label = self.label.trim();
        if label.is_empty() {
            self.id.as_str()
        } else {
            label
        }
    }
}

/// First state in `states` that plays `role`.
pub fn find_state_by_role(states: &[StateDefinition], role: StateRole) -> Option<&StateDefinition> {
    states.iter().find(|s| s.has_role(role.clone()))
}

/// Index of the state a failure of `states[index]` routes to: its `on_fail`, else the nearest
/// earlier `rework_target`. `None` when neither exists.
pub fn fail_target_index(states: &[StateDefinition], index: usize) -> Option<usize> {
    let state = states.get(index)?;
    if let Some(target) = state
        .on_fail
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        if let Some(idx) = states.iter().position(|s| s.id == target) {
            return Some(idx);
        }
    }
    (0..index).rev().find(|i| states[*i].is_rework_target())
}

/// True when `states[index]` is a repair step: the `on_fail` target of an EARLIER state. Repair
/// steps are skipped on the way forward and return to the state that failed.
pub fn is_repair_step(states: &[StateDefinition], index: usize) -> bool {
    let Some(state) = states.get(index) else {
        return false;
    };
    states[..index]
        .iter()
        .any(|earlier| earlier.on_fail.as_deref().map(str::trim) == Some(state.id.as_str()))
}

/// Next ticket-scope state after `index` on the way forward (repair steps and milestone-scope
/// states are skipped). `None` means the ticket has finished its per-ticket states.
pub fn next_forward_index(states: &[StateDefinition], index: usize) -> Option<usize> {
    (index + 1..states.len())
        .find(|i| !states[*i].is_milestone_scope() && !is_repair_step(states, *i))
}

fn default_planning_target_state() -> String {
    "spec_prd".to_string()
}

/// Structured output signal emitted by an invoked agent harness.
/// Rust NEVER makes semantic judgments; it strictly interprets these explicit signals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "signal", rename_all = "snake_case")]
pub enum AgentSignal {
    /// Request to move forward to the next state (or specified target under ToAny).
    Advance {
        #[serde(default)]
        target_state: Option<String>,
        #[serde(alias = "reason")]
        summary: String,
        /// Optional note for other agents (API contracts introduced, shared files touched,
        /// decisions, traps). PRISM records it on the ticket board as a `comment`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        /// Provisioning this slice added that every other worktree needs (a script that
        /// downloads gitignored runtimes or models its tests use). PRISM validates each entry,
        /// appends the accepted ones to the plan's `setup_commands` when the ticket merges and
        /// re-runs setup in open worktrees. See `shared/output-format`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        setup_commands_add: Vec<String>,
    },
    /// Request to move backward to an earlier state to fix a failure or root cause.
    /// If `target_state` is omitted/empty, regresses to the immediately preceding state.
    Regress {
        #[serde(default, alias = "target")]
        target_state: String,
        #[serde(alias = "summary")]
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        /// Only read from the high-stakes reviewer: `"plan"` means the problem is outside this
        /// slice (missing wiring, a fake harness, a cross-cutting defect, a criterion that
        /// cannot be met as written) and goes to the planner; `"slice"` (the default) sends the
        /// work back to the ticket's implementer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
    },
    /// Cross-machine escalation: Implementation agent detected a spec gap or conflict
    /// and requests user permission to return to a specific Planning state.
    EscalateToPlanning {
        #[serde(default = "default_planning_target_state", alias = "target_state")]
        target_planning_state: String,
        #[serde(alias = "summary")]
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
    },
    /// Pause execution for manual user intervention.
    Blocked {
        #[serde(alias = "summary")]
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        /// `"environment"` when the machine is the problem (a tool not installed, permission
        /// denied, no display, a hang): the ticket goes straight to a person as an
        /// `environment_blocker`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
    },
}

impl AgentSignal {
    /// Wire name of the signal (`advance`, `regress`, `escalate_to_planning`, `blocked`).
    pub fn kind(&self) -> &'static str {
        match self {
            AgentSignal::Advance { .. } => "advance",
            AgentSignal::Regress { .. } => "regress",
            AgentSignal::EscalateToPlanning { .. } => "escalate_to_planning",
            AgentSignal::Blocked { .. } => "blocked",
        }
    }

    /// The summary (advance) or reason (every other signal).
    pub fn text(&self) -> &str {
        match self {
            AgentSignal::Advance { summary, .. } => summary,
            AgentSignal::Regress { reason, .. }
            | AgentSignal::EscalateToPlanning { reason, .. }
            | AgentSignal::Blocked { reason, .. } => reason,
        }
    }

    /// True for a `regress` that names `"scope": "plan"` (see [`AgentSignal::Regress`]).
    pub fn is_plan_scope(&self) -> bool {
        matches!(self, AgentSignal::Regress { scope: Some(s), .. } if s.trim().eq_ignore_ascii_case("plan"))
    }

    /// The agent's note for other agents, when it wrote a non-empty one.
    pub fn notes(&self) -> Option<&str> {
        match self {
            AgentSignal::Advance { notes, .. }
            | AgentSignal::Regress { notes, .. }
            | AgentSignal::EscalateToPlanning { notes, .. }
            | AgentSignal::Blocked { notes, .. } => {
                notes.as_deref().map(str::trim).filter(|n| !n.is_empty())
            }
        }
    }
}

/// Which tests a slice is built with; selects the default implementation state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestStrategy {
    /// implement -> qa -> milestone_e2e. The implementer adds end-to-end/integration tests with
    /// the slice; there is no test-first state and no unit tests.
    #[default]
    E2eOnly,
    /// test_author -> implement -> qa -> milestone_e2e (failing tests first).
    Tdd,
}

impl TestStrategy {
    pub fn as_str(&self) -> &'static str {
        match self {
            TestStrategy::E2eOnly => "e2e_only",
            TestStrategy::Tdd => "tdd",
        }
    }
}

impl std::fmt::Display for TestStrategy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionRecord {
    pub from_state: String,
    pub to_state: String,
    pub reason: String,
    pub escalated: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum StateMachineError {
    #[error("state machine has no states configured")]
    EmptyStates,
    #[error("unknown state '{0}'")]
    UnknownState(String),
    #[error("transition from '{from}' to '{to}' is forbidden by policy {policy:?}")]
    ForbiddenTransition {
        from: String,
        to: String,
        policy: TransitionPolicy,
    },
    #[error("already at terminal state '{0}'")]
    AlreadyTerminal(String),
    #[error("state machine is paused awaiting user decision on escalation: {0}")]
    PausedForEscalation(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateMachine {
    pub kind: MachineKind,
    pub policy: TransitionPolicy,
    pub states: Vec<StateDefinition>,
    pub current_index: usize,
    pub paused_escalation: Option<(String, String)>,
    pub history: Vec<TransitionRecord>,
}

impl StateMachine {
    pub fn new(
        kind: MachineKind,
        policy: TransitionPolicy,
        states: Vec<StateDefinition>,
    ) -> Result<Self, StateMachineError> {
        if states.is_empty() {
            return Err(StateMachineError::EmptyStates);
        }
        Ok(Self {
            kind,
            policy,
            states,
            current_index: 0,
            paused_escalation: None,
            history: Vec::new(),
        })
    }

    pub fn default_planning() -> Self {
        Self::new(
            MachineKind::Planning,
            TransitionPolicy::BackAnyForwardOne,
            vec![
                StateDefinition::agent(
                    "discovery",
                    "Discovery (Grill me)",
                    ".prism/agents/discovery-grill-me.md",
                ),
                StateDefinition::agent(
                    "spec_prd",
                    "Specification & PRD",
                    ".prism/agents/spec-architect.md",
                ),
                StateDefinition::agent(
                    "decomposition",
                    "Vertical slice decomposition",
                    ".prism/agents/slice-planner.md",
                ),
                StateDefinition {
                    id: "user_approval".into(),
                    label: "User approval / Ready".into(),
                    ..StateDefinition::default()
                },
            ],
        )
        .expect("default planning states are non-empty")
    }

    pub fn default_implementation() -> Self {
        Self::new(
            MachineKind::Implementation,
            TransitionPolicy::BackAnyForwardOne,
            vec![
                StateDefinition::agent(
                    "make_it_red",
                    "Make it red (TDD)",
                    ".prism/agents/tdd-author.md",
                ),
                StateDefinition::agent(
                    "make_it_green",
                    "Make it green",
                    ".prism/agents/implementer.md",
                ),
                StateDefinition::agent(
                    "perform_qa",
                    "Perform QA (Red-team + Linters)",
                    ".prism/agents/qa-style-reviewer.md",
                ),
                StateDefinition::agent(
                    "vision_e2e",
                    "Vision E2E & Stable release",
                    ".prism/agents/vision-e2e.md",
                ),
            ],
        )
        .expect("default implementation states are non-empty")
    }

    /// Default implementation machine for a test strategy: `tdd` is
    /// [`StateMachine::default_implementation`]; `e2e_only` is implement -> qa -> milestone_e2e
    /// with no test-author state.
    pub fn default_implementation_for(strategy: TestStrategy) -> Self {
        match strategy {
            TestStrategy::Tdd => Self::default_implementation(),
            TestStrategy::E2eOnly => Self::new(
                MachineKind::Implementation,
                TransitionPolicy::BackAnyForwardOne,
                vec![
                    StateDefinition {
                        role: Some(StateRole::Implement),
                        ..StateDefinition::agent(
                            "implement",
                            "Implement + E2E tests",
                            ".prism/agents/e2e-implementer.md",
                        )
                    },
                    StateDefinition {
                        role: Some(StateRole::Qa),
                        ..StateDefinition::agent(
                            "perform_qa",
                            "QA (E2E coverage + red-team)",
                            ".prism/agents/e2e-qa-reviewer.md",
                        )
                    },
                    StateDefinition {
                        role: Some(StateRole::MilestoneE2e),
                        ..StateDefinition::agent(
                            "vision_e2e",
                            "Milestone E2E & Stable release",
                            ".prism/agents/vision-e2e.md",
                        )
                    },
                ],
            )
            .expect("default e2e_only implementation states are non-empty"),
        }
    }

    pub fn current_state(&self) -> &StateDefinition {
        &self.states[self.current_index]
    }

    pub fn index_of(&self, state_id: &str) -> Result<usize, StateMachineError> {
        self.states
            .iter()
            .position(|s| s.id == state_id)
            .ok_or_else(|| StateMachineError::UnknownState(state_id.to_string()))
    }

    /// Index of the first state playing `role`, if any.
    pub fn index_of_role(&self, role: StateRole) -> Option<usize> {
        self.states.iter().position(|s| s.has_role(role.clone()))
    }

    /// ID of the first state playing `role`, if any.
    pub fn state_id_for_role(&self, role: StateRole) -> Option<&str> {
        find_state_by_role(&self.states, role).map(|s| s.id.as_str())
    }

    pub fn can_transition_to(&self, target_index: usize) -> bool {
        if target_index >= self.states.len() || target_index == self.current_index {
            return false;
        }
        match self.policy {
            TransitionPolicy::BackAnyForwardOne => {
                target_index == self.current_index + 1 || target_index < self.current_index
            }
            TransitionPolicy::NextPreviousOnly => {
                target_index == self.current_index + 1
                    || (self.current_index > 0 && target_index == self.current_index - 1)
            }
            TransitionPolicy::ToAny => true,
        }
    }

    /// Apply an explicit AgentSignal. Enforces transition policy and escalation pauses.
    pub fn apply_signal(
        &mut self,
        signal: AgentSignal,
    ) -> Result<&StateDefinition, StateMachineError> {
        if let Some((_, ref reason)) = self.paused_escalation {
            return Err(StateMachineError::PausedForEscalation(reason.clone()));
        }

        match signal {
            AgentSignal::Advance {
                target_state,
                summary,
                ..
            } => {
                let next_idx = match target_state {
                    Some(id) => self.index_of(&id)?,
                    None => {
                        if self.current_index + 1 >= self.states.len() {
                            return Err(StateMachineError::AlreadyTerminal(
                                self.current_state().id.clone(),
                            ));
                        }
                        self.current_index + 1
                    }
                };
                self.transition_to_index(next_idx, summary)
            }
            AgentSignal::Regress {
                target_state,
                reason,
                ..
            } => {
                let target_idx = if target_state.trim().is_empty() {
                    if self.current_index == 0 {
                        return Err(StateMachineError::ForbiddenTransition {
                            from: self.current_state().id.clone(),
                            to: self.current_state().id.clone(),
                            policy: self.policy,
                        });
                    }
                    self.current_index - 1
                } else {
                    self.index_of(&target_state)?
                };
                self.transition_to_index(target_idx, reason)
            }
            AgentSignal::EscalateToPlanning {
                target_planning_state,
                reason,
                ..
            } => {
                self.paused_escalation = Some((target_planning_state.clone(), reason.clone()));
                self.history.push(TransitionRecord {
                    from_state: self.current_state().id.clone(),
                    to_state: format!("planning::{target_planning_state}"),
                    reason,
                    escalated: true,
                });
                Ok(self.current_state())
            }
            AgentSignal::Blocked { reason, .. } => {
                self.paused_escalation = Some(("blocked".into(), reason));
                Ok(self.current_state())
            }
        }
    }

    pub fn clear_escalation(&mut self) {
        self.paused_escalation = None;
    }

    /// Move to `target_index` on PRISM's own authority (failure routing, repair steps, human gate
    /// decisions), recording the move in the history. The transition policy governs what an agent
    /// may ask for, not where the configured flow routes a ticket.
    pub fn force_transition(
        &mut self,
        target_index: usize,
        reason: impl Into<String>,
    ) -> Result<&StateDefinition, StateMachineError> {
        if target_index >= self.states.len() {
            return Err(StateMachineError::UnknownState(format!(
                "index {target_index}"
            )));
        }
        let from_state = self.states[self.current_index].id.clone();
        let to_state = self.states[target_index].id.clone();
        self.current_index = target_index;
        self.history.push(TransitionRecord {
            from_state,
            to_state,
            reason: reason.into(),
            escalated: false,
        });
        Ok(self.current_state())
    }

    fn transition_to_index(
        &mut self,
        target_index: usize,
        reason: String,
    ) -> Result<&StateDefinition, StateMachineError> {
        let from_id = self.states[self.current_index].id.clone();
        let to_id = self.states[target_index].id.clone();
        if !self.can_transition_to(target_index) {
            return Err(StateMachineError::ForbiddenTransition {
                from: from_id,
                to: to_id,
                policy: self.policy,
            });
        }
        self.current_index = target_index;
        self.history.push(TransitionRecord {
            from_state: from_id,
            to_state: to_id,
            reason,
            escalated: false,
        });
        Ok(self.current_state())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_any_forward_one_enforces_gates() {
        let mut sm = StateMachine::default_implementation();
        assert_eq!(sm.current_state().id, "make_it_red");

        // Cannot skip make_it_green directly to perform_qa
        let err = sm
            .apply_signal(AgentSignal::Advance {
                setup_commands_add: Vec::new(),
                target_state: Some("perform_qa".into()),
                summary: "try skip".into(),
                notes: None,
            })
            .unwrap_err();
        assert!(matches!(err, StateMachineError::ForbiddenTransition { .. }));

        // Advance +1 -> make_it_green -> perform_qa
        sm.apply_signal(AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            target_state: None,
            summary: "tests written".into(),
            notes: None,
        })
        .unwrap();
        sm.apply_signal(AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            target_state: None,
            summary: "tests pass".into(),
            notes: None,
        })
        .unwrap();
        assert_eq!(sm.current_state().id, "perform_qa");

        // Can jump straight back to make_it_red (Back Any)
        sm.apply_signal(AgentSignal::Regress {
            target_state: "make_it_red".into(),
            reason: "weak test assertions".into(),
            notes: None,
            scope: None,
        })
        .unwrap();
        assert_eq!(sm.current_state().id, "make_it_red");
    }

    #[test]
    fn escalation_pauses_until_user_clears() {
        let mut sm = StateMachine::default_implementation();
        sm.apply_signal(AgentSignal::EscalateToPlanning {
            target_planning_state: "spec_prd".into(),
            reason: "missing PDF encryption contract".into(),
            notes: None,
        })
        .unwrap();

        assert!(sm.paused_escalation.is_some());
        let err = sm
            .apply_signal(AgentSignal::Advance {
                setup_commands_add: Vec::new(),
                target_state: None,
                summary: "should fail while paused".into(),
                notes: None,
            })
            .unwrap_err();
        assert!(matches!(err, StateMachineError::PausedForEscalation(_)));

        sm.clear_escalation();
        sm.apply_signal(AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            target_state: None,
            summary: "resumed after spec fix".into(),
            notes: None,
        })
        .unwrap();
        assert_eq!(sm.current_state().id, "make_it_green");
    }

    #[test]
    fn roles_default_from_legacy_ids_and_explicit_role_wins() {
        let sm = StateMachine::default_implementation();
        assert_eq!(
            sm.state_id_for_role(StateRole::TestAuthor),
            Some("make_it_red")
        );
        assert_eq!(
            sm.state_id_for_role(StateRole::Implement),
            Some("make_it_green")
        );
        assert_eq!(sm.state_id_for_role(StateRole::Qa), Some("perform_qa"));
        assert_eq!(sm.index_of_role(StateRole::MilestoneE2e), Some(3));

        let custom: StateDefinition = serde_json::from_str(
            r#"{"id": "build", "label": "Build", "agent_spec": null, "role": "implement",
                "required_failing_commands": ["npm test"]}"#,
        )
        .unwrap();
        assert_eq!(custom.effective_role(), Some(StateRole::Implement));
        assert_eq!(
            custom.required_failing_commands,
            vec!["npm test".to_string()]
        );

        // An explicit role overrides the legacy-ID default; unknown IDs have no role.
        let overridden: StateDefinition = serde_json::from_str(
            r#"{"id": "make_it_red", "label": "Custom", "agent_spec": null, "role": "qa"}"#,
        )
        .unwrap();
        assert_eq!(overridden.effective_role(), Some(StateRole::Qa));
        let plain: StateDefinition =
            serde_json::from_str(r#"{"id": "lint", "label": "Lint", "agent_spec": null}"#).unwrap();
        assert_eq!(plain.effective_role(), None);
        assert!(plain.required_failing_commands.is_empty());
    }
}
