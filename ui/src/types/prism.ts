export type TicketStatus =
  | 'queued'
  | 'in_progress'
  | 'in_qa'
  | 'verified'
  | 'blocked'
  | 'awaiting_human'
  | 'superseded';

export type Assignee = 'model' | 'human';

export type TestStrategy = 'e2e_only' | 'tdd';

export type LaunchMode = 'stable' | 'experimental';

/** Stored value; an old stored 'dark+' is read as 'dark' (see resolveThemeMode). */
export type ThemeMode = 'light' | 'dark' | 'system';

export type CoreViewTabId = 'kanban' | 'board' | 'gantt' | 'matrix' | 'prd';
export type ViewTabId = CoreViewTabId | `file:${string}`;

export type TransitionPolicy =
  | 'back_any_forward_one'
  | 'next_previous_only'
  | 'to_any';

export interface StateDefinition {
  id: string;
  label: string;
  agent_spec: string | null;
  required_commands: string[];
  model?: string | null;
  /** Any string; the four legacy names carry default capabilities. */
  role?: string | null;
  required_failing_commands?: string[];
  /** Default: `agent` with an agent spec, else `human_gate`. */
  kind?: 'agent' | 'commands' | 'human_gate' | null;
  rework_target?: boolean | null;
  merge_gate?: boolean | null;
  scope?: 'ticket' | 'milestone' | null;
  resumable?: boolean | null;
  on_fail?: string | null;
  max_rounds?: number | null;
  on_exhausted?: 'planner' | 'human' | null;
  /** For a human gate: what the approver is asked to check. */
  description?: string | null;
}

/** A prompt or agent file and how it relates to its factory default. */
export interface PromptFileStatus {
  path: string;
  group: string;
  purpose: string;
  status: 'default' | 'outdated' | 'modified' | 'missing' | 'custom';
  unknown_placeholders: string[];
  signal_missing: boolean;
}

export interface PromptFileContent {
  path: string;
  content: string;
  default_content: string | null;
  /** Line diff against the factory default; empty when equal. */
  diff: string;
}

export interface Prerequisite {
  name: string;
  check: string;
  install_hint: string;
}

export interface PrerequisiteStatus extends Prerequisite {
  present: boolean;
  detail: string;
}

/** The "Window" settings: a per-user preference, not part of any project. */
/** A skill or an MCP server that exists on this computer, and where it was found. */
export interface ExtraItem {
  name: string;
  /** `project` (the project's own folder) or `tool` (the AI coding tool's own settings). */
  source: 'project' | 'tool';
}

export interface DetectedExtras {
  skills: ExtraItem[];
  mcp_servers: ExtraItem[];
}

export interface WindowPrefs {
  default_width: number;
  default_height: number;
  remember_geometry: boolean;
  reopen_maximized: boolean;
  /** Planning suggestions (sharper answers, edge-case questions, checks) are off. */
  skip_suggestions?: boolean;
  /** Flash the taskbar and notify when the build needs you or finishes while PRISM is not focused. */
  attention_alerts?: boolean;
  last?: { x: number; y: number; width: number; height: number; maximized: boolean } | null;
}

/** A harness plus a model: what actually runs a dispatch. */
export interface AgentPair {
  harness: string;
  model: string;
}

/** Where to go when a pair runs out of usage: another pair, or `"none"` (wait). */
export type FallbackTarget = AgentPair | 'none';

/** `[roles.<role>]`. */
export interface RoleConfig {
  harness?: string | null;
  model?: string | null;
  fallback?: FallbackTarget | null;
}

/** One `[[fallbacks]]` row. */
export interface FallbackRule {
  harness: string;
  model: string;
  to: FallbackTarget;
}

export interface SingleStateMachineConfig {
  policy: TransitionPolicy;
  states: StateDefinition[];
}

export interface DualStateMachineConfig {
  planning: SingleStateMachineConfig;
  implementation: SingleStateMachineConfig;
}

/** `[permissions].mode`: what agents may run. */
export type PermissionMode = 'project_commands' | 'approved_list' | 'allow_everything';

/** `[permissions].reviewers`: what milestone and release-acceptance reviewers may run. */
export type ReviewerPermissions = 'allow_everything' | 'same_as_agents';

/** `[permissions]`. Absent = `project_commands`, reviewers `allow_everything`. */
export interface PermissionsConfig {
  mode: PermissionMode;
  reviewers?: ReviewerPermissions;
  /** Commands the user approved (a command or its leading words). */
  allowed_commands?: string[];
}

/** One allowed command and where it came from. */
export interface AllowEntry {
  command: string;
  source: 'project' | 'git' | 'toolchain' | 'user';
  /** What named it (`setup command`, `required command of state perform_qa`, `added by you`). */
  origin: string;
}

/** The mode and the effective allowlist (empty for allow_everything). */
export interface EffectivePermissions {
  mode: PermissionMode;
  reviewers: ReviewerPermissions;
  entries: AllowEntry[];
}

/** What the wizard's review step shows before the project exists. */
export interface PermissionPreview {
  mode: PermissionMode;
  project_commands: number;
}

export interface HarnessConfig {
  active: string;
  binary_path: string | null;
  skills: string[];
  mcp_servers: string[];
  /** Legacy Claude Code `--permission-mode`; prefer `[permissions]`. */
  claude_permission_mode?: string | null;
  claude_lean?: boolean;
  claude_tools?: string[];
}

export interface RunnerConfig {
  max_steps_per_ticket: number;
  backoff_secs: number[];
  thread_budget_chars: number;
  max_qa_rounds: number;
  max_replans_per_subject: number;
  max_budget_usd_per_dispatch?: number | null;
  /** Spending cap for the whole run: -1 = unlimited, positive = USD, unset/null = not set. */
  max_run_usd?: number | null;
  session_reuse: 'resume' | 'fresh';
  resume_max_idle_secs: number;
  resume_max_context_tokens: number;
  usage_probe_secs?: number[];
  max_usage_wait_secs?: number;
  limit_cross_check?: AgentPair | null;
  command_timeout_secs?: number | null;
  scratch_keep_bytes?: number;
  scratch_warn_bytes?: number;
  max_parallel_heavy?: number;
  heavy_commands?: string[];
  dedupe_gate_commands?: boolean;
  quiet_wait_secs?: number;
  auto_decide?: "recommended" | "ask";
}

export interface PlanningConfig {
  default_model: string;
  default_execution_model: string;
  generic_prompt_due_diligence: boolean;
  /** Legacy and ignored (the UI guide is chosen in `[design]`); old configs still carry it. */
  ui_default_profile?: string;
  test_strategy?: TestStrategy;
  spec_path?: string;
  /** Plans of 20+ slices whose longest chain exceeds this share of the slices are restructured. */
  max_critical_path_ratio?: number;
}

export interface GitConfig {
  use_worktrees: boolean;
  worktree_root: string;
  stable_tag_prefix: string;
}

export interface UiConfig {
  theme: string;
  chrome_budget_px: number;
  command_palette_shortcuts: string[];
  orthogonal_gantt_connectors: boolean;
}

export interface ModelEndpointConfig {
  provider: string;
  display_name: string | null;
  base_url: string;
  model: string;
  family: string | null;
  api_key_file: string | null;
  context_window: number | null;
  max_output: number | null;
  vision: boolean;
  reasoning: boolean;
  tools: boolean;
}

export interface ModelsConfig {
  allowed: string[];
  denied: string[];
  aliases: Record<string, string>;
  list_models_command: string[] | null;
  endpoints: Record<string, ModelEndpointConfig>;
}

export interface ModelCatalog {
  harness: string;
  discovered_models: string[];
  effective_models: string[];
  aliases: Record<string, string>;
  allowed: string[];
  denied: string[];
  endpoints: string[];
  verified: boolean;
  from_cache: boolean;
  updated_at_epoch_secs: number;
  warnings: string[];
}

export interface ModelCheckReport {
  requested: string;
  resolved_model: string;
  allowed_by_policy: boolean;
  is_endpoint: boolean;
  endpoint_name: string | null;
  base_url: string | null;
  models_probe_ok: boolean | null;
  chat_probe_ok: boolean | null;
  latency_ms: number | null;
  ok: boolean;
  verified: boolean;
  message: string;
}

export interface StandupReviewConfig {
  enabled: boolean;
  tts_engine: string;
  tts_voice: string;
  output_dir: string;
  require_all_milestone_slices: boolean;
}

export interface DesignConfig {
  /** "prism", "none" or a project-relative markdown path. */
  system: string;
  phone: boolean;
}

export interface PrismConfig {
  harness: HarnessConfig;
  planning: PlanningConfig;
  context_limits: Record<string, number>;
  git: GitConfig;
  ui: UiConfig;
  models: ModelsConfig | null;
  standup_review: StandupReviewConfig | null;
  runner?: RunnerConfig | null;
  /** `[design]`: the UI guide agents follow when they build or review an app (absent = PRISM's own, phone pass on). */
  design?: DesignConfig | null;
  /** `[budget]`: the switch for cost tracking and limits (absent = on). */
  budget?: BudgetConfig | null;
  /** `[nav]`: code navigation for agents (absent = on, built-in backends only). */
  nav?: NavConfig | null;
  /** `[pricing]`: where model prices come from (absent = models.dev, refreshed daily). */
  pricing?: PricingConfig | null;
  roles?: Record<string, RoleConfig>;
  fallbacks?: FallbackRule[];
  harnesses?: Record<string, { binary_path?: string | null }>;
  permissions?: PermissionsConfig | null;
  state_machines: DualStateMachineConfig;
}

export interface ModelAssignment {
  model: string;
  rationale: string;
  user_override: boolean;
  context_tokens: number;
}

export interface ReleaseMilestone {
  id: string;
  version: string;
  label: string;
  required_tickets: string[];
  vision_e2e_passed: boolean;
  stable_git_tag: string | null;
  standup_review_artifact?: string | null;
  /** The scope this milestone's tickets work in (very large repositories). */
  scope?: string | null;
}

export interface Ticket {
  id: string;
  title: string;
  description: string;
  status: TicketStatus;
  depends_on: string[];
  layers_impacted: string[];
  implementation_state: string;
  model_assignment: ModelAssignment;
  worktree_branch: string | null;
  milestone_id: string | null;
  assignee?: Assignee;
  /** At most 3 checks, each verifiable end to end. */
  acceptance_criteria?: string[];
  /** Files and directories the slice expects to create or modify. */
  owned_paths?: string[];
  /** skeleton | component | integration | vertical (default vertical). */
  kind?: 'skeleton' | 'component' | 'integration' | 'vertical';
  /** For an integration slice: ids of the components it wires in. */
  integrates?: string[];
  /** The scope this ticket works in; none for work on the whole project. */
  scope?: string | null;
}

export interface TicketDag {
  project_id: string;
  project_name: string;
  domain_profile?: string;
  architectural_layers: string[];
  output_layers: string[];
  tickets: Ticket[];
  milestones: ReleaseMilestone[];
  /** Commands PRISM runs once in every new worktree (install dependencies). */
  setup_commands?: string[];
}

export interface QueuedFeedbackItem {
  id: string;
  ticket_id: string;
  message: string;
  source: string;
  status: string;
}

export interface ConfigSummary {
  active_harness: string;
  default_planning_model: string;
  default_execution_model: string;
  theme: string;
  chrome_budget_px: number;
  available_models: string[];
  model_aliases: Record<string, string>;
  models_verified: boolean;
  models_from_cache: boolean;
  models_updated_at_epoch_secs: number;
  model_probe_warnings: string[];
  context_limits: Record<string, number>;
  standup_review: StandupReviewConfig;
}

export interface WorkspaceSnapshot {
  workspace_root: string;
  dag_path: string;
  dag: TicketDag;
  waves: string[][];
  ready_ticket_ids: string[];
  launch_mode: LaunchMode;
  active_stable_tag: string | null;
  config: ConfigSummary;
  feedback_queue: QueuedFeedbackItem[];
}

export interface WorkspaceSummary {
  workspace_root: string;
  project_id: string;
  project_name: string;
  active_phase: string;
  verified_tickets: number;
  total_tickets: number;
  last_modified_epoch_secs: number;
  active_harness: string;
  is_active: boolean;
}

export interface LaunchTargetConfig {
  command: string;
  args: string[];
  cwd?: string | null;
  env?: Record<string, string>;
  description?: string | null;
}

export interface LaunchConfig {
  stable: LaunchTargetConfig;
  experimental: LaunchTargetConfig;
}

export interface CreateProjectRequest {
  workspace_root: string;
  project_id: string;
  project_name: string;
  harness: string;
  planning_model: string;
  execution_model?: string | null;
  skills: string[];
  mcp_servers: string[];
  generic_prompt_due_diligence: boolean;
  prd_markdown: string;
  dag: TicketDag;
  qa_required_commands?: string[] | null;
  launch_config?: LaunchConfig | null;
  test_strategy?: TestStrategy;
  /** The wizard's explicit "Run without asking me for permission" choice. */
  run_without_asking?: boolean;
  e2e_vision_model?: string | null;
  advisor_model?: string | null;
  /** Workflow template the implementation flow comes from (default `prism-e2e`). */
  workflow?: string | null;
  /** Values for the template's parameters; unset ones default to the plan's gate commands. */
  workflow_params?: Record<string, string[]>;
  planning_calls?: PlanningCall[];
  /** The planner's proposed spending cap, kept with the workspace for Settings. */
  budget?: BudgetProposal | null;
  /** The cap the person approved in the wizard (-1 = unlimited); unset writes none. */
  run_cap_usd?: number | null;
  /** The checks, edge-case decisions and clarifications the person confirmed. */
  spec_record?: SpecRecord | null;
  /** The folder already holds the project: it is imported in place, not created. */
  import?: boolean;
  /** With `import`: the folders or globs the scan was limited to. */
  import_paths?: string[];
  /** With an imported folder: the scope the plan is made for. */
  import_scope?: string | null;
}

/** One command the scan of an imported folder found (`setup`, `build`, `test`, `lint`, `e2e`, `launch`). */
export interface DetectedCommand {
  role: string;
  command: string;
  source: string;
}

export type ProjectKind =
  | 'web_app'
  | 'desktop_app'
  | 'tui_app'
  | 'cli'
  | 'library'
  | 'embedded_firmware'
  | 'kernel_subsystem'
  | 'rtl'
  | 'pcb'
  | 'cad3d'
  | 'unknown';

export type DetectionConfidence = 'high' | 'medium' | 'low';

export type PackState = 'not_needed' | 'installed' | 'needs_approval' | 'not_installed' | 'not_available_yet';

/** One reason a kind scored (`signal` is the id in the detection spec, e.g. `R4`). */
export interface DetectionReason {
  signal: string;
  weight: number;
  text: string;
}

export interface DetectionCandidate {
  kind: ProjectKind;
  subkind: string | null;
  score: number;
  reasons: DetectionReason[];
}

export interface DetectionRecommendation {
  /** Workflow id; empty when no flow exists for the kind yet. */
  flow: string;
  extra_flows: string[];
  tdd: boolean;
  test_strategy: string | null;
  scaffold: string | null;
  domain_profile: string | null;
  pack: string | null;
  pack_state: PackState;
  needs_scope: boolean;
  /** Key of a caveat line, e.g. `detect/hdl-target`. */
  note: string | null;
}

/** What kind of project a folder looks like, from its file names and a few small files. */
export interface ProjectDetection {
  kind: ProjectKind;
  subkind: string | null;
  confidence: DetectionConfidence;
  candidates: DetectionCandidate[];
  secondary: ProjectKind[];
  recommendation: DetectionRecommendation | null;
  languages: string[];
  scan: {
    source: string;
    files_listed: number;
    files_classified: number;
    vendored: number;
    truncated: boolean;
    probes: number;
    elapsed_ms: number;
  };
}

/** What PRISM found by reading a folder that is being imported (no agent involved). */
export interface ProjectDossier {
  name: string;
  root: string;
  kind: 'app' | 'cli' | 'library' | 'unknown';
  stack: string[];
  languages: { name: string; files: number }[];
  manifests: { path: string; kind: string; summary: string[] }[];
  docs: { path: string; text: string; truncated: boolean }[];
  commands: DetectedCommand[];
  tests: {
    test_files: number;
    folders: string[];
    runners: string[];
    naming: string[];
    e2e_globs: string[];
    e2e_total: number;
    e2e_real: number;
    e2e_stand_in: number;
    stand_in_files: string[];
  };
  conventions: { source_roots: string[]; test_location: string; test_naming: string };
  tree: string[];
  recent_commits: string[];
  skipped_sensitive: number;
  needs_e2e_harness: boolean;
  /** More files than the safety limit: the counts are lower bounds. */
  truncated?: boolean;
  /** The files were listed with `git ls-files`. */
  via_git?: boolean;
  /** The folders or globs the scan was limited to (empty = everything). */
  paths?: string[];
  total_files?: number;
  scanned_files?: number;
  /** Files not read, per top-level folder and reason. */
  left_out?: { folder: string; files: number; why: string }[];
  /** Pairs of paths that differ only by letter case (they break on Windows and macOS). */
  case_collisions?: string[];
  case_collision_total?: number;
  /** The kind of project this looks like and the flow to suggest (absent for older dossiers). */
  detection?: ProjectDetection;
}

/** The cap the planner proposes, with the range it expects and how sure it is (0 to 1). */
export interface BudgetProposal {
  proposed_usd: number;
  low_usd: number;
  high_usd: number;
  confidence: number;
  rationale: string;
  baseline_usd: number;
  /** `planner` (its numbers, validated) or `baseline` (PRISM's own estimate). */
  source: string;
}

/** An agent's ask for another cap; it changes nothing until a person approves it. */
export interface BudgetRequest {
  id: string;
  proposed_usd: number;
  reason: string;
  requested_by: string;
  created_epoch_secs: number;
  status: 'pending' | 'approved' | 'declined';
}

/** `[budget]`: false switches cost tracking and limits off entirely. */
export interface BudgetConfig {
  enabled: boolean;
}

export type PricingSource = 'models.dev' | 'aws' | 'url' | 'file' | 'none';

export interface PricingConfig {
  source: PricingSource;
  url?: string | null;
  refresh_hours: number;
}

/** USD per million tokens. */
export interface ModelPrice {
  input: number;
  output: number;
  cache_read: number;
  cache_write: number;
  tiers?: { context_over: number; input: number; output: number; cache_read: number; cache_write: number }[];
}

export interface PriceStatus {
  enabled: boolean;
  source: PricingSource;
  url: string | null;
  refresh_hours: number;
  /** Epoch seconds the table in use was fetched; null when it never was. */
  fetched_at: number | null;
  stale: boolean;
  loaded: boolean;
  models: number;
  overrides: number;
  /** A fallback or problem: offline, the aws CLI missing, a broken overrides file. */
  note: string | null;
}

/** One role of the project and the price of the model that runs it. */
export interface PriceRow {
  role: string;
  harness: string;
  model: string;
  provider: string | null;
  price: ModelPrice | null;
  origin: 'override' | 'source' | null;
}

export interface PricingView {
  status: PriceStatus;
  rows: PriceRow[];
  /** Typed prices of models no role uses (role and harness are empty). */
  other_overrides?: PriceRow[];
}

/** The cost panel's projection of what the rest of the plan should cost. */
export interface CostProjection {
  spent_usd: number;
  remaining_usd: number;
  projected_total_usd: number;
  low_usd: number;
  high_usd: number;
  remaining_slices: number;
  source: 'history' | 'defaults';
  price_basis: string | null;
}

export interface BudgetView {
  /** False: cost tracking and limits are off (spend is still recorded). */
  enabled: boolean;
  mode: 'unset' | 'unlimited' | 'capped';
  cap_usd: number | null;
  spent_usd: number;
  /** A one-off cap of the current run (`prism run --max-usd`). */
  run_override_usd: number | null;
  paused_at_cap: boolean;
  raise_to_usd: number;
  proposal: BudgetProposal | null;
  requests: BudgetRequest[];
  problem: string | null;
}

export interface TokenUsage {
  input_tokens: number;
  output_tokens: number;
  cache_creation_input_tokens: number;
  cache_read_input_tokens: number;
  cost_micro_usd: number;
  dispatches: number;
  estimated: boolean;
  turns: number;
}

export interface PlanningCall {
  label: string;
  model: string;
  usage: TokenUsage;
}

export interface LintFinding {
  code: string;
  subject: string;
  message: string;
}

export interface EpicSummary {
  id: string;
  title: string;
  scope: string;
  milestone_id: string;
  depends_on: string[];
  ticket_ids: string[];
}

export interface PlanProgressEvent {
  message: string;
  progress: { stage: string; [key: string]: unknown };
}

export interface GenerateProjectPlanRequest {
  project_name: string;
  target_user: string;
  core_workflows: string;
  constraints: string;
  /** Harness that plans (e.g. "claude"); with it, planning ignores the open project's settings. */
  harness?: string;
  planning_model: string;
  execution_model: string;
  discovery_summary?: string | null;
  /** Vague answers the person replaced with sharper ones. */
  clarifications?: Clarification[];
  /** An existing project folder to plan changes for (imported, not created). */
  import_root?: string | null;
  /** With `import_root`: read only these repo-relative folders or globs. */
  import_paths?: string[];
  /** With an imported folder: the scope the plan is made for. */
  import_scope?: string | null;
}

export type CheckSource = 'user-confirmed' | 'agent-proposed';

/** A plain-language check of "how we'll know it works". */
export interface SpecCheck {
  text: string;
  source: CheckSource;
  user_will_verify: boolean;
}

export interface ProposedCheck {
  text: string;
  why: string;
}

/** "What should happen when ...?" with 2 or 3 answers; the first is the planner's pick. */
export interface EdgeQuestion {
  question: string;
  why: string;
  options: string[];
}

export interface PlanProposals {
  checks: ProposedCheck[];
  questions: EdgeQuestion[];
}

export interface EdgeDecision {
  question: string;
  choice: string;
  user_decided: boolean;
}

/** A vague answer and the sharper words the person chose. */
export interface Clarification {
  field: string;
  original: string;
  chosen: string;
}

export interface PlanDecisions {
  checks: SpecCheck[];
  decisions: EdgeDecision[];
}

export interface SpecRecord {
  checks: SpecCheck[];
  decisions: EdgeDecision[];
  clarifications: Clarification[];
}

export interface VagueAnswer {
  field: string;
  text: string;
}

export interface RewriteSuggestion {
  field: string;
  original: string;
  vague_terms: string[];
  rewrites: string[];
  why: string;
}

/** Slice counts by kind and how wide a plan can run. */
export interface PlanStats {
  slices: number;
  skeleton: number;
  component: number;
  integration: number;
  vertical: number;
  critical_path: number;
  waves: number;
  max_wave_width: number;
  average_wave_width: number;
}

export interface GeneratedProjectPlan {
  model: string;
  harness: string;
  summary: string;
  prd_markdown: string;
  dag: TicketDag;
  qa_required_commands: string[];
  launch_config: LaunchConfig | null;
  stack?: string;
  stack_justification?: string;
  epics?: EpicSummary[];
  /** Lint findings still true after the automatic repair round. */
  warnings?: LintFinding[];
  planning_calls?: PlanningCall[];
  /** What the build is expected to cost and the cap proposed for it. */
  budget?: BudgetProposal | null;
  setup_commands?: string[];
  prerequisites?: Prerequisite[];
  stats?: PlanStats | null;
  /** Checks and edge-case questions the planner proposes for the person to look at. */
  proposals?: PlanProposals;
  /** What the person confirmed so far. */
  spec_record?: SpecRecord;
}

/** One line of a cost estimate (`vertical`, `planner`, `acceptance`, ...). */
export interface EstimateLine {
  item: string;
  count: number;
  each_usd: number;
  usd: number;
}

/** What the new work is expected to cost (the increment only). */
export interface BaselineEstimate {
  lines: EstimateLine[];
  total_usd: number;
  low_usd: number;
  high_usd: number;
  /** The cap that would cover it, with headroom. */
  proposed_usd: number;
  confidence: number;
  source: string;
  history_tickets: number;
  price_basis?: string | null;
}

/** What the person asks for in "Add to this project". Blank harness and models use the project's. */
export interface IncrementRequest {
  description: string;
  constraints?: string;
  harness?: string | null;
  planning_model?: string | null;
  execution_model?: string | null;
  /** Plan the work inside this scope; none for work on the whole project. */
  scope?: string | null;
}

/** A new ticket that must finish before an existing, still queued ticket may start. */
export interface IncrementPrerequisite {
  new_ticket: string;
  target: string;
}

/** A planned increment, for review; nothing is written until `applyProjectIncrement`. */
export interface IncrementPlan {
  milestone_label: string;
  tickets: Ticket[];
  prerequisite_for?: IncrementPrerequisite[];
  /** Markdown appended to the specification under an "Increment N" heading. */
  spec_addendum: string;
  decisions?: PlanDecisions;
  proposals?: PlanProposals;
  budget_estimate?: BaselineEstimate | null;
  warnings?: LintFinding[];
  planning_calls?: PlanningCall[];
}

/** How an applied increment reached the project. */
export interface ApplyIncrementResult {
  /** `written` (files changed and committed) or `queued` (a run is active and applies it). */
  mode: 'written' | 'queued';
  commit: string | null;
  run_started: boolean;
  message: string;
}

export interface AgentSpecFile {
  name: string;
  relative_path: string;
  content: string;
}

export interface WorkspaceFileEntry {
  relative_path: string;
  name: string;
  language: string;
  size_bytes: number;
}

export interface WorkspaceFileContent {
  relative_path: string;
  language: string;
  content: string;
}

export interface GitStatusEntry {
  code: string;
  path: string;
}

export interface GitDiffLine {
  kind: 'context' | 'removed' | 'added';
  old_line: number | null;
  new_line: number | null;
  content: string;
}

export interface GitDiffFile {
  path: string;
  lines: GitDiffLine[];
}

export interface GitDiffReport {
  branch: string;
  status_entries: GitStatusEntry[];
  diff_files: GitDiffFile[];
  stable_tags: string[];
}

export type RunStatus = 'idle' | 'running' | 'paused' | 'blocked' | 'completed';

export interface EscalationRecord {
  ticket_id: string;
  kind: string;
  target_planning_state: string | null;
  reason: string;
  resolved: boolean;
  resolution_note: string | null;
}

export interface CommandExecutionLog {
  command: string;
  exit_code: number | null;
  success: boolean;
  stdout: string;
  stderr: string;
}

export interface RunEvent {
  timestamp_epoch_secs: number;
  ticket_id: string | null;
  milestone_id: string | null;
  event_type: string;
  state: string | null;
  model: string | null;
  command: string | null;
  exit_code: number | null;
  tokens: number | null;
  usage?: TokenUsage | null;
  estimated?: boolean;
  session?: { resumed: boolean; idle_secs: number | null; session_id: string | null } | null;
  /** The pair that ran the dispatch, and whether it was a fallback. */
  agent?: { harness: string; model: string; fallback: boolean } | null;
  message: string;
}

/** An agent pair that is out of usage, and the tickets waiting for it. */
export interface UsageWait {
  pair: AgentPair;
  since_epoch_secs: number;
  resume_at_epoch_secs: number | null;
  next_probe_at_epoch_secs: number;
  reason: string;
  probes?: number;
  gave_up?: boolean;
  tickets?: string[];
}

export interface TicketUsageWait {
  harness: string;
  model: string;
  since_epoch_secs: number;
  resume_at_epoch_secs: number | null;
}

export interface SessionRecord {
  session_id: string;
  last_used_epoch_secs: number;
  dispatches: number;
  last_context_tokens: number;
  model: string;
}

export interface TicketRunState {
  ticket_id: string;
  status: TicketStatus;
  resolved_model: string;
  worktree_branch: string | null;
  worktree_path: string | null;
  context_tokens: number;
  attempts: number;
  escalation: EscalationRecord | null;
  pending_resolution_note?: string | null;
  last_command_logs?: CommandExecutionLog[];
  qa_rounds?: number;
  sessions?: Record<string, SessionRecord>;
  fail_rounds?: Record<string, number>;
  /** Set while the ticket is parked at a human gate: the ID of that state. */
  awaiting_approval?: string | null;
  /** Set while the ticket waits for an exhausted agent pair. */
  waiting_for_usage?: TicketUsageWait | null;
  /** Set while the ticket waits for a person's answer to the request with this key. */
  awaiting_request?: string | null;
  /** What the harnesses reported as cost for this ticket's dispatches, in millionths of a dollar. */
  cost_micro_usd?: number;
  /** The promotion a card asks a person to approve (escalation kind `promotion`). */
  pending_promotion?: TicketPromotion | null;
  /** Every run of a step of this ticket, oldest first. */
  runs?: StepRun[];
}

/** One run of a step of a ticket. */
export interface StepRun {
  state_id: string;
  round: number;
  /** The model that ran it; `commands` for a commands step. */
  model: string;
  /** `passed`/`failed` for a commands step; the agent's signal or `error`. */
  result: string;
  command?: string;
  exit_code?: number | null;
  /** The file with the run's full output, relative to the project. */
  log?: string | null;
  failed?: boolean;
}

/** A move of a ticket to a stronger model (`[escalation]`). */
export interface TicketPromotion {
  trigger: string;
  from_pair: AgentPair;
  to_pair: AgentPair;
  state_id: string;
  evidence?: string;
}

/** An add-on pack that needs a person (`pack_needs_approval`, `pack_changed`, `pack_failing`). */
export interface PackAlert {
  pack: string;
  kind: 'pack_needs_approval' | 'pack_changed' | 'pack_failing';
  version: string;
  detail: string;
  since_epoch_secs: number;
}

/** One add-on pack in Settings > AI tools > Add-ons. */
export interface Addon {
  id: string;
  version: string;
  dir: string;
  source: string;
  signed: boolean;
  trust: 'approved' | 'new' | 'changed';
  on: boolean;
}

/** The brief a human gate shows above its buttons. */
export interface GateBrief {
  text: string;
}

/** One required evidence file of a ticket's flow. */
export interface EvidenceRow {
  name: string;
  path: string;
  status: 'present' | 'missing';
}

export interface RunState {
  run_id: string;
  status: RunStatus;
  dag_path: string;
  domain_profile: string;
  max_parallel: number;
  integration_branch: string;
  started_at_epoch_secs: number;
  updated_at_epoch_secs: number;
  pause_requested: boolean;
  tickets: Record<string, TicketRunState>;
  milestones_completed: string[];
  events: RunEvent[];
  pending_milestone_replans?: { milestone_id: string; reason: string }[];
  /** Add-on packs that are new, changed or failing, by pack id. */
  pack_alerts?: Record<string, PackAlert>;
  replan_attempts?: Record<string, number>;
  usage_by_model?: Record<string, TokenUsage>;
  usage_by_role?: Record<string, TokenUsage>;
  /** Ticket ID or `milestone:<id>` -> why the planner handed it to a human. */
  needs_human?: Record<string, string>;
  /** Open requests for a person (environment problem or decision), by subject. */
  human_requests?: Record<
    string,
    {
      key: string;
      kind: 'environment' | 'decision' | 'permission' | 'scope';
      title: string;
      command?: string;
      tickets: string[];
      /** A scope request: the scope, the paths asked for and the tier they would join (`change` or `read`). */
      scope?: string;
      paths?: string[];
      tier?: string;
    }
  >;
  usage_by_harness?: Record<string, TokenUsage>;
  usage_on_fallback?: TokenUsage;
  /** Agent pairs that are out of usage right now. */
  waiting_for_usage?: UsageWait[];
  /** The last run was stopped at once (its interrupted steps are requeued). */
  stopped?: boolean;
  /** Agent steps in flight right now (empty when no run is active). */
  active_steps?: ActiveStep[];
  /** Release acceptance after the final milestone (the full state; the status shows a summary). */
  acceptance?: {
    round: number;
    phase: string;
    percent?: number | null;
    issues?: { id: string; severity: 'critical' | 'major' | 'minor' }[];
    outcome?: string | null;
  } | null;
}

/** One step in flight: an agent step, or a command PRISM runs itself (gate, setup, ...). */
export interface ActiveStep {
  /** The ticket, or `milestone:<id>`, or `planner:<subject>`. */
  ticket_id: string;
  /** The state of an agent step; the kind of check for a command step ("merge gate"). */
  state_id: string;
  agent: string;
  since_epoch_secs: number;
  /** Absent in older run states: an agent step. */
  kind?: 'agent' | 'command';
  /** The command a command step is running. */
  command?: string;
}

export type RunPhase =
  | 'not_started'
  | 'running'
  | 'pausing'
  | 'paused'
  | 'stopped'
  | 'blocked'
  | 'completed';

/** What a run is doing, whoever started it (the app or `prism run` in a terminal). */
export interface RunControlStatus {
  phase: RunPhase;
  pid: number | null;
  pause_pending: boolean;
  working: ActiveStep[];
  awaiting_human: string[];
  awaiting_approval: string[];
  blocked: string[];
  /** Cards and decisions that are not tickets and wait for a person (`acceptance:round-1`). */
  waiting_subjects?: string[];
  waiting_for_usage: string[];
  waiting_for_base?: string[];
  /** The release-acceptance stage (after the final milestone): round, percent, issue counts. */
  acceptance?: AcceptanceSummary | null;
}

/** Where release acceptance is: shown as one line next to the run controls. */
export interface AcceptanceSummary {
  round: number;
  phase: string;
  /** Works-for-user percent of the latest walkthrough; null when not measured. */
  percent: number | null;
  critical: number;
  major: number;
  minor: number;
  outcome?: string | null;
}

/** The one-line acceptance status: "Acceptance round 2 · 70% works for a user · 1 critical / 2 major / 0 minor". */
export function acceptanceLine(summary: AcceptanceSummary): string {
  const percent =
    summary.percent === null || summary.percent === undefined
      ? 'not measured'
      : `${summary.percent}% works for a user`;
  const end = summary.outcome ? ` · ${summary.outcome.replace(/_/g, ' ')}` : '';
  return `Acceptance round ${summary.round} · ${percent} · ${summary.critical} critical / ${summary.major} major / ${summary.minor} minor${end}`;
}

/** The one-line status next to the run controls. */
export function runStatusLine(status: RunControlStatus | null): string {
  if (!status) return 'Not started';
  switch (status.phase) {
    case 'running': {
      const waitingOnYou = [
        ...new Set([
          ...status.blocked,
          ...status.awaiting_human,
          ...status.awaiting_approval,
          ...(status.waiting_subjects ?? []),
        ]),
      ].sort();
      if (status.working.length === 0 && waitingOnYou.length > 0) {
        return `Waiting for you: ${waitingOnYou.join(', ')}`;
      }
      const n = status.working.filter((w) => w.kind !== 'command').length;
      const checks = status.working
        .filter((w) => w.kind === 'command')
        .map((w) => `${w.ticket_id} ${w.state_id}${w.command ? `: ${w.command}` : ''}`);
      const agents = `${n} agent${n === 1 ? '' : 's'} working`;
      if (checks.length === 0) return `Running · ${agents}`;
      const checkText = `${checks.length} check${checks.length === 1 ? '' : 's'} running (${checks.join('; ')})`;
      return n === 0 ? `Running · ${checkText}` : `Running · ${agents}, ${checkText}`;
    }
    case 'pausing':
      return status.working.length === 0
        ? 'Pausing — no agent step is in flight'
        : `Pausing — waiting for ${status.working.map((w) => w.ticket_id).join(', ')} to finish their step`;
    case 'paused':
      return 'Paused';
    case 'stopped':
      return 'Stopped';
    case 'blocked':
      return 'Blocked — waiting for you';
    case 'completed':
      return 'Completed';
    default:
      return 'Not started';
  }
}

/** Result of stopping the active run at once. */
export interface StopRunResult {
  stopped: boolean;
  interrupted: ActiveStep[];
  message: string;
  state: RunState;
}

/** Escalation kinds the autonomous planner resolves without a human. */
export const PLANNER_RESOLVABLE_KINDS = [
  'escalate_to_planning',
  'step_cap',
  'merge_gate_failed',
  'required_command_failed',
  'rework_loop',
  'budget_exceeded',
  'declared_deviation',
  'decision',
];

export type BoardKind =
  | 'attempt'
  | 'handoff'
  | 'review'
  | 'gate'
  | 'comment'
  | 'decision'
  | 'plan_change';

export interface BoardEntry {
  id: string;
  timestamp_epoch_secs: number;
  /** A ticket ID, `milestone:<id>`, or `general`. */
  subject: string;
  kind: BoardKind;
  author_role: string;
  author_model?: string | null;
  state_id?: string | null;
  body: string;
  metadata?: Record<string, unknown>;
  /** Tokens and cost of the dispatch this entry reports, when known. */
  usage?: TokenUsage | null;
}

export interface TicketUsage {
  usage: TokenUsage;
  fresh_dispatches: number;
  resumed_dispatches: number;
}

export interface WorkspaceActivity {
  active_run_pid: number | null;
  /** A run was asked for and its runner has not taken the run lock yet. */
  starting?: boolean;
  board: BoardEntry[];
  usage_by_model: Record<string, TokenUsage>;
  usage_by_role: Record<string, TokenUsage>;
  usage_by_harness?: Record<string, TokenUsage>;
  usage_on_fallback?: TokenUsage;
  fresh: TokenUsage;
  resumed: TokenUsage;
  by_ticket: Record<string, TicketUsage>;
  pending_requests: number;
}

/** Result of a request an active run applies asynchronously. */
export interface ControlResult {
  /** False: only requested; the active run applies it at its next step. */
  applied: boolean;
  run_active: boolean;
  message: string;
  state: RunState;
}

export interface StartRunResult {
  started: boolean;
  already_running: boolean;
  active_pid: number | null;
  message: string;
  state: RunState;
}

export interface LaunchResult {
  mode: LaunchMode;
  git_ref: string;
  checkout_path: string;
  command_line: string;
  exit_code: number | null;
  ok: boolean;
  stdout: string;
  stderr: string;
  message: string;
}

export interface PlanningChatResponse {
  model: string;
  harness: string;
  summary: string;
  signal: Record<string, unknown> | null;
  raw_output: string;
  dispatched_feedback_ids: string[];
  updated_queue: QueuedFeedbackItem[];
}

// ---------------------------------------------------------------------------------------------
// Workflow templates (implementation flows kept as data)
// ---------------------------------------------------------------------------------------------

export type WorkflowStepKind = 'agent' | 'commands' | 'human_gate';

export interface WorkflowStep {
  id: string;
  label: string;
  kind: WorkflowStepKind;
  role: string | null;
  /** Runs once per milestone, not per slice. */
  milestone: boolean;
  /** Runs only after another step failed. */
  repair: boolean;
  on_fail: string | null;
  max_rounds: number | null;
  on_exhausted: 'human' | 'planner' | null;
  /** Plain sentence: where a failure goes. */
  failure: string;
}

export interface WorkflowParameter {
  name: string;
  kind: string;
  description: string;
  optional: boolean;
  default: string[];
}

export interface WorkflowSummary {
  id: string;
  name: string;
  description: string;
  best_for: string;
  source_title: string;
  source_url: string;
  attribution_note: string;
  origin: 'factory' | 'workspace' | 'user';
  status: 'factory' | 'default' | 'outdated' | 'modified' | 'custom' | 'user';
  steps: WorkflowStep[];
  parameters: WorkflowParameter[];
  readme: string;
}

export interface WorkflowListing {
  workflows: WorkflowSummary[];
  applied: string | null;
  run_active: boolean;
  default_id: string;
}

export interface WorkflowApplyReport {
  id: string;
  backup: string;
  agents_written: string[];
  agents_kept: string[];
  states: string[];
  values: Record<string, string[]>;
}

export type ModelSource = 'detected' | 'configured' | 'typed';

/** One model in a picker (from `list_model_entries`). */
export interface ModelEntry {
  id: string;
  display_name: string;
  family: 'haiku' | 'sonnet' | 'opus' | 'fable' | 'other';
  harness: string;
  source: ModelSource;
  found: boolean;
}

/** One agent CLI as found on this machine (from `detect_harnesses`). */
export interface HarnessInfo {
  name: string;
  display_name: string;
  found: boolean;
  version: string | null;
  path: string | null;
  experimental: boolean;
}

/** One program code navigation can use (the backend's `detect_nav_tools`). */
export interface NavTool {
  /** `rg`, `ctags`, or a language server's binary name. */
  id: string;
  name: string;
  /** `tool` (baseline) or `language_server` (reported only: available for exact navigation later). */
  kind: 'tool' | 'language_server';
  found: boolean;
  version: string | null;
  path: string | null;
  purpose: string;
  /** Where the program in use comes from (null when not found). */
  source: 'bundled' | 'downloaded' | 'configured' | 'path' | 'override' | null;
  /** `source` in words. */
  source_label: string;
  /** PRISM has a pinned build for this computer that it can download into its own tools folder. */
  can_download: boolean;
  /** What the download would fetch (empty when it cannot). */
  download_version: string;
  download_url: string;
  download_license: string;
  download_folder: string;
}

/** `[nav]`: code navigation for agents (`prism nav`). Absent = on, built-in backends only. */
export interface NavConfig {
  enabled?: boolean | null;
  provider?: string | null;
  answer_tokens?: number | null;
  /** Your own ripgrep (full path), used after PRISM's bundled and downloaded one and before PATH. */
  rg_path?: string | null;
  /** Your own universal-ctags (full path), same order. */
  ctags_path?: string | null;
}

/** What the new-project wizard's "This computer is ready" card shows (the backend's `check_computer`). */
export interface ComputerCheck {
  claude: {
    found: boolean;
    version: string | null;
    path: string | null;
    /** `null`: the installed tool cannot say without a model call, so only "Installed" is shown. */
    signed_in: boolean | null;
  };
  git: { found: boolean; version: string | null; signed_in: null };
  gh: { found: boolean; version: string | null; signed_in: boolean | null };
  others: HarnessInfo[];
}

/** The answers and choices the wizard keeps between closing and reopening (a JSON document). */
export interface WizardDraft {
  version: 1;
  updated_at: string;
  source: 'new' | 'import' | 'github';
  step_key: string;
  project_name: string;
  workspace_root: string;
  workspace_root_touched: boolean;
  target_user: string;
  core_workflows: string;
  constraints: string;
  run_how: string;
  planning_model: string;
  execution_model: string;
  harness: string;
  workflow_id: string;
  test_strategy: string;
  run_without_asking: boolean;
  ask_every_time: boolean;
  generic_due_diligence: boolean;
}

export interface RecentProject {
  path: string;
  name: string;
  exists: boolean;
}

export interface RecentProjects {
  recent: RecentProject[];
  last: string | null;
}

/** One card on Your projects: a remembered or open project and what is known of it right now. */
export interface ProjectCard {
  path: string;
  name: string;
  /** False when the folder was moved or deleted. */
  exists: boolean;
  /** Live status read from the plan; null for a missing folder or one whose plan cannot be read. */
  summary: WorkspaceSummary | null;
  /** Raw reason a folder that exists has no summary. */
  problem: string | null;
}

/** What a chosen folder is (the backend's `inspect_folder`). */
export interface FolderInspection {
  exists: boolean;
  writable: boolean;
  empty: boolean;
  is_git_repo: boolean;
  is_prism_project: boolean;
  prism_summary?: {
    name: string;
    tickets_total: number;
    tickets_done: number;
    milestones: number;
  };
  problem?: string;
  /** The project was made by a newer PRISM and must not be opened. */
  format_problem?: string;
}

/** A repository address the backend accepted (`validate_repo_url`). */
export interface RepoUrlInfo {
  /** `owner/repo`, or the repository name alone. */
  display_name: string;
  /** The repository name: the default name of the folder it is copied into. */
  folder_name: string;
  url: string;
}

export type CloneErrorKind =
  | 'invalid_url'
  | 'auth_failed'
  | 'not_found'
  | 'network'
  | 'destination_not_empty'
  | 'cancelled'
  | 'other';

export interface CloneProgressEvent {
  phase: string;
  percent: number | null;
}

export interface GhStatus {
  installed: boolean;
  signed_in: boolean;
}

/** One repository from `gh repo list`. */
export interface GhRepo {
  name: string;
  nameWithOwner: string;
  description?: string | null;
  isPrivate: boolean;
  updatedAt?: string | null;
  url: string;
  /** Size in kilobytes, as GitHub reports it. */
  diskUsage?: number | null;
}

// ---- Scopes: one part of a very large repository -------------------------------------------

export interface ScopeChecks {
  setup?: string[];
  ticket?: string[];
  milestone?: string[];
}

/** A scope file (`.prism/scopes/<id>.toml`). A missing `enabled` means on. */
export interface Scope {
  id: string;
  name: string;
  description?: string;
  enabled?: boolean;
  /** Folders or files PRISM may change. */
  change: string[];
  /** Agents may read these; any change is refused. */
  read?: string[];
  /** On disk so the checks can run; never shown to agents. */
  build?: string[];
  build_files?: string[];
  checkout?: 'sparse' | 'full' | null;
  checks?: ScopeChecks;
}

/** A scope with what the window shows next to it. */
export interface ScopeView extends Scope {
  display_name: string;
  milestones: number;
  tickets: number;
  done: number;
  unfinished: number;
  /** The step word of the first ticket not done (empty when there is none). */
  busy: string;
}

export interface ScopeList {
  scopes: ScopeView[];
  problems: string[];
  /** Ticket id to the sentence its card shows while its scope is switched off. */
  waiting: Record<string, string>;
}

export interface ScopeTreeNode {
  path: string;
  name: string;
  is_dir: boolean;
  files: number;
}

export interface ScopeSuggestion {
  path: string;
  files: number;
  reason: string;
  tier: 'change' | 'read';
}

export interface ScopeCheckStep {
  phase: 'setup' | 'ticket' | 'milestone';
  command: string;
  exit_code: number | null;
  passed: boolean;
  seconds: number;
  output_tail: string;
}

export interface ScopeCheckReport {
  scope: string;
  checkout: 'sparse' | 'full';
  files_on_disk: number;
  steps: ScopeCheckStep[];
}

export interface ScopeCheckEvent {
  scope: string;
  command: string;
  state: 'running' | 'passed' | 'failed';
}

export interface ScopeNeed {
  tracked_files: number;
  required_above: number;
  needs_scope: boolean;
}
