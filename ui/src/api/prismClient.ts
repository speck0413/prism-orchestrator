import { FIXTURE_PLACE } from '../markdown/fixtures';
import { invoke } from '@tauri-apps/api/core';
import { modelDisplayName } from '../utils/words';
import { listen } from '@tauri-apps/api/event';
import {
  bindPreviewTickets,
  previewCheck,
  previewNeed,
  previewRemove,
  previewSave,
  previewScopeGet,
  previewScopeList,
  previewSetEnabled,
  previewSuggest,
  previewTree,
  seedPreviewScopes,
} from './previewScopes';
import {
  STARTER_EXECUTION_MODEL,
  STARTER_HARNESS,
  STARTER_PLANNING_MODEL,
} from './starterDefaults';
import sampleDagJson from '../../../.prism/tickets-dag.json';
import type {
  EffectivePermissions,
  PermissionMode,
  PermissionPreview,
  BudgetProposal,
  BudgetRequest,
  BudgetView,
  DetectedExtras,
  CostProjection,
  PricingSource,
  PricingView,
  RunnerConfig,
  AgentSpecFile,
  ControlResult,
  CreateProjectRequest,
  DetectionCandidate,
  DetectionRecommendation,
  PackState,
  ProjectDetection,
  ProjectDossier,
  ProjectKind,
  GeneratedProjectPlan,
  GenerateProjectPlanRequest,
  GitDiffReport,
  LaunchMode,
  LaunchResult,
  ModelCatalog,
  ModelEntry,
  ModelSource,
  HarnessInfo,
  NavTool,
  RecentProjects,
  ModelCheckReport,
  ModelsConfig,
  PlanDecisions,
  IncrementRequest,
  IncrementPlan,
  ApplyIncrementResult,
  PlanningChatResponse,
  PlanProgressEvent,
  PlanProposals,
  RewriteSuggestion,
  VagueAnswer,
  PrismConfig,
  QueuedFeedbackItem,
  RunState,
  StandupReviewConfig,
  StartRunResult,
  StopRunResult,
  ActiveStep,
  RunControlStatus,
  RunPhase,
  StepRun,
  Ticket,
  TicketDag,
  TicketRunState,
  WorkspaceActivity,
  WorkspaceFileContent,
  WorkspaceFileEntry,
  WorkspaceSnapshot,
  WorkspaceSummary,
  ProjectCard,
  FolderInspection,
  RepoUrlInfo,
  CloneErrorKind,
  CloneProgressEvent,
  Scope,
  ScopeCheckEvent,
  ScopeCheckReport,
  ScopeList,
  ScopeNeed,
  ScopeSuggestion,
  ScopeTreeNode,
  ScopeView,
  GhStatus,
  ComputerCheck,
  WizardDraft,
  GhRepo,
  PromptFileStatus,
  PromptFileContent,
  Prerequisite,
  PrerequisiteStatus,
  WindowPrefs,
  Addon,
  EvidenceRow,
  GateBrief,
  WorkflowApplyReport,
  WorkflowListing,
  WorkflowStep,
  WorkflowSummary,
} from '../types/prism';

/** True inside the PRISM desktop app; false in the browser preview used by the Playwright suite. */
export function isDesktopRuntime(): boolean {
  return isTauriRuntime();
}

/**
 * Browser preview only, for tests: `window.__PRISM_PREVIEW_POLL_MS = 200` makes the app poll the
 * way the desktop app does; setting `window.__PRISM_PREVIEW_READS_FAIL = true` makes the reads
 * fail, as when the project folder cannot be read.
 */
export function previewPollMs(): number | null {
  if (typeof window === 'undefined' || isTauriRuntime()) return null;
  const ms = (window as unknown as { __PRISM_PREVIEW_POLL_MS?: number }).__PRISM_PREVIEW_POLL_MS;
  return typeof ms === 'number' && ms > 0 ? ms : null;
}

/** Browser preview, for tests: `window.__PRISM_PREVIEW_CAN_ASSIGN = true` lets the board assign a ticket. */
export function previewCanAssign(): boolean {
  return Boolean(
    typeof window !== 'undefined' &&
      !isTauriRuntime() &&
      (window as unknown as { __PRISM_PREVIEW_CAN_ASSIGN?: boolean }).__PRISM_PREVIEW_CAN_ASSIGN,
  );
}

function previewReadsFail(): boolean {
  return Boolean(
    typeof window !== 'undefined' &&
      (window as unknown as { __PRISM_PREVIEW_READS_FAIL?: boolean }).__PRISM_PREVIEW_READS_FAIL,
  );
}

/**
 * Browser preview, for tests: `window.__PRISM_PREVIEW_FAIL = { start_run: 'text' }` makes that
 * one call fail with the given text, the way the desktop app's backend reports an error.
 */
function previewFail(op: string): void {
  if (typeof window === 'undefined') return;
  const fails = (window as unknown as { __PRISM_PREVIEW_FAIL?: Record<string, string> }).__PRISM_PREVIEW_FAIL;
  const text = fails?.[op];
  if (typeof text === 'string') throw new Error(text);
}

function isTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in (window as unknown as Record<string, unknown>)
  );
}

/**
 * Mirrors prism-core's TicketDag::compute_parallel_waves() for browser/Playwright mode.
 */
export function computeParallelWaves(dag: TicketDag): string[][] {
  const inDegree = new Map<string, number>();
  const dependents = new Map<string, string[]>();

  for (const t of dag.tickets) {
    inDegree.set(t.id, t.depends_on.length);
    for (const dep of t.depends_on) {
      const list = dependents.get(dep) ?? [];
      list.push(t.id);
      dependents.set(dep, list);
    }
  }

  const waves: string[][] = [];
  let processed = 0;

  while (processed < dag.tickets.length) {
    const currentWave: string[] = [];
    for (const [id, deg] of inDegree.entries()) {
      if (deg === 0) currentWave.push(id);
    }
    currentWave.sort();
    if (currentWave.length === 0) {
      throw new Error('Cycle detected in ticket DAG');
    }

    for (const id of currentWave) {
      inDegree.delete(id);
      for (const child of dependents.get(id) ?? []) {
        const deg = inDegree.get(child);
        if (deg !== undefined) {
          inDegree.set(child, deg - 1);
        }
      }
    }

    processed += currentWave.length;
    waves.push(currentWave);
  }

  return waves;
}

function computeReadyTicketIds(dag: TicketDag): string[] {
  const verified = new Set(
    dag.tickets.filter((t) => t.status === 'verified').map((t) => t.id),
  );
  return dag.tickets
    .filter(
      (t) =>
        t.status === 'queued' && t.depends_on.every((dep) => verified.has(dep)),
    )
    .map((t) => t.id);
}

function createDefaultModelsConfig(): ModelsConfig {
  return {
    allowed: [],
    denied: [],
    aliases: {
      planning: 'claude-agent/claude-sonnet-5',
      fast: 'inkling-2-mini',
      e2e_vision: 'claude-agent/claude-sonnet-5',
    },
    list_models_command: null,
    endpoints: {
      'inkling-2-mini': {
        provider: 'openai_compatible',
        display_name: 'Inkling 2 Mini (Tailnet)',
        base_url: 'https://local-llm.example:18753/v1',
        model: 'inkling-2-mini',
        family: 'inkling',
        api_key_file: '~/.config/prism/local-llm-key',
        context_window: 131072,
        max_output: 32768,
        vision: true,
        reasoning: true,
        tools: true,
      },
    },
  };
}

export function resolveModelAlias(
  modelsCfg: ModelsConfig | null | undefined,
  modelOrAlias: string,
): string {
  let current = modelOrAlias.trim();
  if (!current || !modelsCfg) return current;
  const visited = new Set<string>();
  for (let i = 0; i < 8; i++) {
    if (visited.has(current)) break;
    visited.add(current);
    const next = modelsCfg.aliases[current]?.trim();
    if (!next) break;
    current = next;
  }
  return current;
}

export function computeEffectiveModelPool(
  modelsCfg: ModelsConfig | null | undefined,
  discovered: string[],
): string[] {
  const cfg = modelsCfg ?? {
    allowed: [],
    denied: [],
    aliases: {},
    list_models_command: null,
    endpoints: {},
  };

  const allowedSet = new Set<string>();
  for (const item of cfg.allowed) {
    const trimmed = item.trim();
    if (trimmed) {
      allowedSet.add(trimmed);
      const resolved = resolveModelAlias(cfg, trimmed);
      if (resolved) allowedSet.add(resolved);
    }
  }

  const deniedSet = new Set<string>();
  for (const item of cfg.denied) {
    const trimmed = item.trim();
    if (trimmed) {
      deniedSet.add(trimmed);
      const resolved = resolveModelAlias(cfg, trimmed);
      if (resolved) deniedSet.add(resolved);
    }
  }

  const enforceAllowlist = allowedSet.size > 0;
  const pool = new Set<string>();
  for (const raw of discovered) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const resolved = resolveModelAlias(cfg, trimmed);
    if (!resolved) continue;
    if (enforceAllowlist && !allowedSet.has(resolved) && !allowedSet.has(trimmed)) {
      continue;
    }
    if (deniedSet.has(resolved) || deniedSet.has(trimmed)) {
      continue;
    }
    pool.add(resolved);
  }
  return [...pool].sort();
}

function computeActiveAliases(
  modelsCfg: ModelsConfig | null | undefined,
  effectivePool: string[],
): Record<string, string> {
  if (!modelsCfg) return {};
  const poolSet = new Set(effectivePool);
  const deniedSet = new Set(
    modelsCfg.denied.flatMap((d) => {
      const t = d.trim();
      return t ? [t, resolveModelAlias(modelsCfg, t)] : [];
    }),
  );
  const active: Record<string, string> = {};
  for (const [alias, target] of Object.entries(modelsCfg.aliases)) {
    const a = alias.trim();
    if (!a || !target.trim() || deniedSet.has(a)) continue;
    const resolved = resolveModelAlias(modelsCfg, a);
    if (poolSet.has(resolved) && !deniedSet.has(resolved)) {
      active[a] = resolved;
    }
  }
  return active;
}

const PREVIEW_OTHER_MODEL = 'qwen3-coder';
const CLAUDE_PREVIEW_MODEL_IDS = ['claude-haiku-5-5', 'claude-sonnet-5-5', 'claude-opus-5-5'];

/** The models a project actually chose: defaults, roles, endpoints and aliases. */
export function configuredFallbackModels(config: PrismConfig): string[] {
  const modelsCfg = config.models ?? createDefaultModelsConfig();
  const set = new Set<string>();
  // Context-limit keys are limits, not choices: never part of the model list.
  if (config.planning.default_model.trim()) {
    set.add(resolveModelAlias(modelsCfg, config.planning.default_model));
  }
  if (config.planning.default_execution_model.trim()) {
    set.add(resolveModelAlias(modelsCfg, config.planning.default_execution_model));
  }
  for (const role of Object.values(config.roles ?? {})) {
    if (role.model?.trim()) set.add(resolveModelAlias(modelsCfg, role.model.trim()));
  }
  for (const [epKey, ep] of Object.entries(modelsCfg.endpoints)) {
    if (epKey.trim()) set.add(epKey.trim());
    if (ep.model.trim()) set.add(ep.model.trim());
  }
  for (const target of Object.values(modelsCfg.aliases)) {
    const resolved = resolveModelAlias(modelsCfg, target);
    if (resolved) set.add(resolved);
  }
  return [...set].sort();
}

function createDefaultConfig(overrides?: Partial<PrismConfig>): PrismConfig {
  const base: PrismConfig = {
    harness: {
      // A Claude Code project: the preview's models are Claude's, and a ticket runs on the project's tool.
      active: 'claude',
      binary_path: null,
      skills: [],
      mcp_servers: [],
    },
    planning: {
      default_model: 'claude-opus',
      default_execution_model: 'claude-haiku',
      generic_prompt_due_diligence: true,
      ui_default_profile: 'facet-mui-vscode-dense',
    },
    context_limits: {
      default: 100000,
      'claude-haiku': 100000,
      'claude-sonnet': 150000,
      'claude-agent/claude-sonnet-5': 150000,
      'claude-sonnet-5.5': 150000,
      'claude-opus': 150000,
      'gemini-neon': 200000,
      'inkling-2-mini': 90000,
      'local-qwen': 64000,
    },
    git: {
      use_worktrees: true,
      worktree_root: '.prism/worktrees',
      stable_tag_prefix: 'prism-stable-',
    },
    ui: {
      theme: 'dark',
      chrome_budget_px: 122,
      command_palette_shortcuts: ['Ctrl+P', 'Ctrl+K'],
      orthogonal_gantt_connectors: true,
    },
    models: createDefaultModelsConfig(),
    standup_review: {
      enabled: false,
      tts_engine: 'kokoro',
      tts_voice: 'af_heart',
      output_dir: '.prism/reviews',
      require_all_milestone_slices: true,
    },
    state_machines: {
      planning: {
        policy: 'back_any_forward_one',
        states: [
          {
            id: 'discovery',
            label: 'Discovery (Grill me)',
            agent_spec: '.prism/agents/discovery-grill-me.md',
            required_commands: [],
          },
          {
            id: 'spec_prd',
            label: 'Specification',
            agent_spec: '.prism/agents/spec-architect.md',
            required_commands: [],
          },
          {
            id: 'decomposition',
            label: 'Break the work into tickets',
            agent_spec: '.prism/agents/slice-planner.md',
            required_commands: [],
          },
          {
            id: 'user_approval',
            label: 'User approval / Ready',
            agent_spec: null,
            required_commands: [],
          },
        ],
      },
      implementation: {
        policy: 'back_any_forward_one',
        states: [
          {
            id: 'make_it_red',
            label: 'Make it red (TDD)',
            agent_spec: '.prism/agents/tdd-author.md',
            required_commands: [],
          },
          {
            id: 'make_it_green',
            label: 'Make it green',
            agent_spec: '.prism/agents/implementer.md',
            required_commands: [],
          },
          {
            id: 'perform_qa',
            label: 'Perform QA (Red-team + Linters)',
            agent_spec: '.prism/agents/qa-style-reviewer.md',
            required_commands: ['cargo clippy -- -D warnings', 'cargo test'],
          },
          {
            id: 'vision_e2e',
            label: 'Vision E2E & Stable release',
            agent_spec: '.prism/agents/vision-e2e.md',
            required_commands: [],
          },
        ],
      },
    },
  };
  return { ...base, ...overrides };
}

function defaultAgentSpecs(): AgentSpecFile[] {
  return [
    {
      name: 'discovery-grill-me.md',
      relative_path: '.prism/agents/discovery-grill-me.md',
      content:
        '# Discovery (Grill Me)\n\nAsk focused batch questions to deconstruct scope, constraints, and non-goals before drafting the PRD.\n',
    },
    {
      name: 'implementer.md',
      relative_path: '.prism/agents/implementer.md',
      content:
        '# Implementer\n\nImplement the minimal vertical slice to turn TDD assertions green while preserving strict Rust/UI boundaries.\n',
    },
    {
      name: 'qa-style-reviewer.md',
      relative_path: '.prism/agents/qa-style-reviewer.md',
      content:
        '# QA & Style Reviewer\n\nAudit diffs against linters, WCAG 2.1 AA focus rings, and <= 122 px vertical chrome invariants.\n',
    },
    {
      name: 'vision-e2e.md',
      relative_path: '.prism/agents/vision-e2e.md',
      content:
        '# Vision E2E\n\nRun Playwright visual and functional assertions before tagging prism-stable-*.\n',
    },
  ];
}

interface BrowserModelCacheState {
  discovered_models: string[];
  verified: boolean;
  from_cache: boolean;
  updated_at_epoch_secs: number;
  warnings: string[];
}

interface BrowserWorkspaceRecord {
  workspace_root: string;
  dag: TicketDag;
  config: PrismConfig;
  model_cache: BrowserModelCacheState;
  launch_mode: LaunchMode;
  feedback_queue: QueuedFeedbackItem[];
  agent_specs: AgentSpecFile[];
  files: Record<string, WorkspaceFileContent>;
  git_report: GitDiffReport;
  run_state: RunState;
  last_modified_epoch_secs: number;
  is_open: boolean;
  /** Browser preview: the proposal and requests of the budget screen. */
  budget_state?: { proposal: BudgetProposal | null; requests: BudgetRequest[] };
}

function createInitialRunState(dag: TicketDag, config: PrismConfig): RunState {
  const now = Math.floor(Date.now() / 1000);
  const tickets: Record<string, TicketRunState> = {};
  for (const t of dag.tickets) {
    tickets[t.id] = {
      ticket_id: t.id,
      status: t.status,
      resolved_model: resolveModelAlias(config.models, t.model_assignment.model),
      worktree_branch: t.worktree_branch,
      worktree_path: t.worktree_branch ? `.prism/worktrees/${t.id.toLowerCase()}` : null,
      context_tokens: t.model_assignment.context_tokens,
      attempts: t.status === 'queued' ? 0 : 1,
      escalation:
        t.status === 'blocked'
          ? {
              ticket_id: t.id,
              kind: 'escalate_to_planning',
              target_planning_state: 'spec_prd',
              reason:
                'Missing incremental PDF annotation flattening contract in docs/PRD.md; confirm whether existing digital signatures should be invalidated.',
              resolved: false,
              resolution_note: null,
            }
          : null,
      pending_resolution_note: null,
      last_command_logs: [],
    };
  }
  return {
    run_id: `run-${now}`,
    status: dag.tickets.some((t) => t.status === 'blocked') ? 'blocked' : 'idle',
    dag_path: '.prism/tickets-dag.json',
    domain_profile: dag.domain_profile ?? 'ui_ux_app',
    max_parallel: 2,
    integration_branch: 'master',
    started_at_epoch_secs: now - 30,
    updated_at_epoch_secs: now,
    pause_requested: false,
    tickets,
    milestones_completed: dag.milestones
      .filter((m) => m.vision_e2e_passed)
      .map((m) => m.id),
    events: [
      {
        timestamp_epoch_secs: now - 20,
        ticket_id: 'T03',
        milestone_id: 'm1-core-viewer',
        event_type: 'command_exit',
        state: 'perform_qa',
        model: 'claude-sonnet',
        command: 'cargo clippy -- -D warnings',
        exit_code: 0,
        tokens: 61800,
        message: 'required_command `cargo clippy -- -D warnings` passed (exit 0)',
      },
      {
        timestamp_epoch_secs: now - 10,
        ticket_id: 'T07',
        milestone_id: 'm3-annotations-export',
        event_type: 'escalation',
        state: 'make_it_red',
        model: 'claude-opus',
        command: null,
        exit_code: null,
        tokens: 81000,
        message:
          'Escalated to planning::spec_prd: Missing incremental PDF annotation flattening contract.',
      },
    ],
  };
}

function createInitialModelCache(config: PrismConfig): BrowserModelCacheState {
  return {
    discovered_models: configuredFallbackModels(config),
    verified: false,
    from_cache: true,
    updated_at_epoch_secs: Math.floor(Date.now() / 1000) - 60,
    warnings: [],
  };
}

const SECONDARY_DAG: TicketDag = {
  project_id: 'prism-telemetry-cli',
  project_name: 'PRISM Telemetry CLI',
  domain_profile: 'cli-observability',
  architectural_layers: ['Collector', 'Storage', 'CLI Output'],
  output_layers: ['CLI Output'],
  tickets: [
    {
      id: 'P01',
      title: 'Structured JSONL event collector & CLI tail',
      description: 'Stream structured telemetry events to stdout.',
      status: 'verified',
      depends_on: [],
      layers_impacted: ['Collector', 'CLI Output'],
      implementation_state: 'vision_e2e',
      model_assignment: {
        model: 'claude-haiku',
        rationale: 'A small command-line ticket.',
        user_override: false,
        context_tokens: 24500,
      },
      worktree_branch: 'prism/P01',
      milestone_id: 'm1-telemetry',
    },
    {
      id: 'P02',
      title: 'SQLite ring buffer & context token summary command',
      description: 'Persist token histograms and print summary table.',
      status: 'in_progress',
      depends_on: ['P01'],
      layers_impacted: ['Storage', 'CLI Output'],
      implementation_state: 'make_it_green',
      model_assignment: {
        model: 'claude-sonnet',
        rationale: 'Handles SQLite WAL indexing and summary formatting.',
        user_override: false,
        context_tokens: 68200,
      },
      worktree_branch: 'prism/P02',
      milestone_id: 'm1-telemetry',
    },
  ],
  milestones: [
    {
      id: 'm1-telemetry',
      version: 'v0.1.0',
      label: 'Telemetry Core',
      required_tickets: ['P01', 'P02'],
      vision_e2e_passed: false,
      stable_git_tag: null,
      standup_review_artifact: null,
    },
  ],
};

/**
 * Browser preview only, for tests: files added to every preview project before the app starts
 * (`window.__PRISM_PREVIEW_SEED_FILES = { 'docs/crlf.md': 'a\r\nb\r\n' }`), and `window.__prismPreviewDisk`
 * to read or change a file behind the app's back, as an agent writing to the project folder would.
 */
function previewSeedFiles(): Record<string, WorkspaceFileContent> {
  if (typeof window === 'undefined' || isTauriRuntime()) return {};
  const seed = (window as unknown as { __PRISM_PREVIEW_SEED_FILES?: Record<string, string> })
    .__PRISM_PREVIEW_SEED_FILES;
  const out: Record<string, WorkspaceFileContent> = {};
  for (const [path, content] of Object.entries(seed ?? {})) {
    out[path] = {
      relative_path: path,
      language: /\.md$/i.test(path) ? 'markdown' : 'plaintext',
      content,
    };
  }
  return out;
}

function makeDefaultFiles(projectName: string, dag: TicketDag): Record<string, WorkspaceFileContent> {
  return {
    ...previewSeedFiles(),
    'src/lib.rs': {
      relative_path: 'src/lib.rs',
      language: 'rust',
      content: `// ${projectName} — Deterministic Rust core\npub fn workspace_project() -> &'static str {\n    "${dag.project_id}"\n}\n`,
    },
    'prism.config.toml': {
      relative_path: 'prism.config.toml',
      language: 'ini',
      content: `[harness]\nactive = "opencode"\n\n[planning]\ndefault_model = "claude-opus"\n`,
    },
    '.prism/design/prism/ui-guide.md': {
      relative_path: '.prism/design/prism/ui-guide.md',
      language: 'markdown',
      content: '# PRISM UI guide\n\nThe look and feel rules agents follow when they build an app with a screen.\n',
    },
    '.prism/tickets-dag.json': {
      relative_path: '.prism/tickets-dag.json',
      language: 'json',
      content: JSON.stringify(dag, null, 2),
    },
    'docs/PRD.md': {
      relative_path: 'docs/PRD.md',
      language: 'markdown',
      content: `# Specification — ${projectName}\n\n## Overview\nA project built ticket by ticket.\n`,
    },
  };
}

const primaryWorkspaceRoot = '/workspace/prism-starter';
const secondaryWorkspaceRoot = '/workspace/prism-telemetry-cli';

const primaryDefaultConfig = createDefaultConfig();
const secondaryDefaultConfig = createDefaultConfig({
  harness: {
    active: 'opencode',
    binary_path: null,
    skills: [],
    mcp_servers: [],
  },
  planning: {
    default_model: 'claude-sonnet',
    default_execution_model: 'claude-haiku',
    generic_prompt_due_diligence: true,
    ui_default_profile: 'facet-mui-vscode-dense',
  },
});

const browserWorkspaces = new Map<string, BrowserWorkspaceRecord>([
  [
    primaryWorkspaceRoot,
    {
      workspace_root: primaryWorkspaceRoot,
      dag: structuredClone(sampleDagJson as TicketDag),
      config: primaryDefaultConfig,
      model_cache: createInitialModelCache(primaryDefaultConfig),
      launch_mode: 'stable',
      feedback_queue: [
        {
          id: 'fb-1',
          ticket_id: 'T03',
          message:
            'Verify HiDPI tile sharpness at 200% zoom before marking Vision E2E green.',
          source: 'planning_chat',
          status: 'queued',
        },
      ],
      agent_specs: defaultAgentSpecs(),
      files: makeDefaultFiles('Folio', sampleDagJson as TicketDag),
      git_report: {
        branch: 'master',
        status_entries: [
          { code: 'M', path: 'src/lib.rs' },
          { code: 'M', path: 'prism.config.toml' },
        ],
        diff_files: [
          {
            path: 'src/lib.rs',
            lines: [
              { kind: 'context', old_line: 1, new_line: 1, content: 'pub mod config;' },
              { kind: 'removed', old_line: 2, new_line: null, content: 'pub mod legacy_runner;' },
              { kind: 'added', old_line: null, new_line: 2, content: 'pub mod harness;' },
              { kind: 'added', old_line: null, new_line: 3, content: 'pub mod worktree;' },
              { kind: 'context', old_line: 3, new_line: 4, content: 'pub mod state_machine;' },
            ],
          },
        ],
        stable_tags: ['prism-stable-v0.1.0'],
      },
      last_modified_epoch_secs: Math.floor(Date.now() / 1000) - 180,
      run_state: createInitialRunState(
        structuredClone(sampleDagJson as TicketDag),
        primaryDefaultConfig,
      ),
      is_open: true,
    },
  ],
  [
    secondaryWorkspaceRoot,
    {
      workspace_root: secondaryWorkspaceRoot,
      dag: structuredClone(SECONDARY_DAG),
      config: secondaryDefaultConfig,
      model_cache: createInitialModelCache(secondaryDefaultConfig),
      launch_mode: 'experimental',
      feedback_queue: [],
      agent_specs: defaultAgentSpecs(),
      files: makeDefaultFiles('PRISM Telemetry CLI', SECONDARY_DAG),
      git_report: {
        branch: 'prism/P02',
        status_entries: [{ code: 'M', path: 'src/lib.rs' }],
        diff_files: [
          {
            path: 'src/lib.rs',
            lines: [
              { kind: 'context', old_line: 1, new_line: 1, content: 'pub fn collect_events() {}' },
              { kind: 'added', old_line: null, new_line: 2, content: 'pub fn summarize_tokens() -> usize { 68200 }' },
            ],
          },
        ],
        stable_tags: [],
      },
      run_state: createInitialRunState(structuredClone(SECONDARY_DAG), secondaryDefaultConfig),
      last_modified_epoch_secs: Math.floor(Date.now() / 1000) - 3600,
      is_open: false,
    },
  ],
]);

let activeBrowserWorkspaceRoot = primaryWorkspaceRoot;

const DEFAULT_PREVIEW_RUNNER: RunnerConfig = {
  max_steps_per_ticket: 16,
  backoff_secs: [30, 120, 480],
  thread_budget_chars: 2400,
  max_qa_rounds: 3,
  max_replans_per_subject: 3,
  max_budget_usd_per_dispatch: null,
  session_reuse: 'resume',
  resume_max_idle_secs: 3300,
  resume_max_context_tokens: 150000,
};

function previewProposal(): BudgetProposal {
  return {
    proposed_usd: 40,
    low_usd: 28,
    high_usd: 64,
    confidence: 0.55,
    rationale: previewMarkdownOn()
      ? FIXTURE_PLACE
      : 'Eight component tickets and one integration pass; the OCR runtime is unproven here.',
    baseline_usd: 32,
    source: 'planner',
  };
}

/** Browser preview only: `?preview=phase4` shows a usage wait, a human gate and fallback usage. */
function previewScenario(): string | null {
  try {
    return new URLSearchParams(window.location.search).get('preview');
  } catch {
    return null;
  }
}

/** `&md=1`: every read-only text place gets the same formatted sample (bold, a list, code, a diagram, hostile HTML). */
function previewMarkdownOn(): boolean {
  try {
    return new URLSearchParams(window.location.search).get('md') === '1';
  } catch {
    return false;
  }
}

/** `?preview=acceptance` shows release acceptance in round 2 at 70%. */
function previewAcceptance(): boolean {
  return previewScenario() === 'acceptance';
}

/** `phase5` is `phase4` plus a waiting milestone check and a filled board. */
function previewHas(scenario: 'phase4' | 'phase5'): boolean {
  const current = previewScenario();
  return current === scenario || (scenario === 'phase4' && current === 'phase5');
}

if (!isTauriRuntime() && previewHas('phase4')) {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    const now = Math.floor(Date.now() / 1000);
    const pair = { harness: 'claude', model: 'claude-haiku-5-5' };
    const waiting = record.run_state.tickets['T05'];
    if (waiting) {
      waiting.waiting_for_usage = {
        ...pair,
        since_epoch_secs: now - 600,
        resume_at_epoch_secs: now + 3600,
      };
    }
    record.run_state.waiting_for_usage = [
      {
        pair,
        since_epoch_secs: now - 600,
        resume_at_epoch_secs: now + 3600,
        next_probe_at_epoch_secs: now + 3600,
        reason: "You've hit your 5-hour limit · resets 6:50am (America/Chicago)",
        probes: 0,
        gave_up: false,
        tickets: previewHas('phase5') ? ['T05', 'milestone:m2-search'] : ['T05'],
      },
    ];
    const gated = record.dag.tickets.find((t) => t.id === 'T06');
    const gatedState = record.run_state.tickets['T06'];
    if (gated && gatedState) {
      gated.status = 'awaiting_human';
      gated.implementation_state = 'review';
      gatedState.status = 'awaiting_human';
      gatedState.awaiting_approval = 'review';
    }
    record.config = {
      ...record.config,
      roles: {
        implement: { harness: 'claude', model: 'claude-haiku-5-5' },
        qa: { harness: 'claude', model: 'claude-sonnet-5', fallback: 'none' },
      },
      fallbacks: [
        {
          harness: 'claude',
          model: 'claude-haiku-5-5',
          to: { harness: 'opencode', model: 'claude-agent/claude-haiku-5-5' },
        },
      ],
    };
  }
}

/**
 * Run-header scenarios (browser preview): `?preview=notstarted|starting|building|pausing|usage|paused|
 * finished`. Each starts from a calm project (nothing stuck) and sets only what its state needs.
 */
const RUN_HEADER_SCENARIOS = [
  'notstarted',
  'starting',
  'building',
  'pausing',
  'usage',
  'paused',
  'finished',
];
if (!isTauriRuntime() && RUN_HEADER_SCENARIOS.includes(previewScenario() ?? '')) {
  const scenario = previewScenario();
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    const now = Math.floor(Date.now() / 1000);
    for (const t of record.dag.tickets) {
      if (t.status === 'blocked') t.status = 'queued';
      const rs = record.run_state.tickets[t.id];
      if (rs && rs.status === 'blocked') rs.status = 'queued';
    }
    record.config = {
      ...record.config,
      runner: { ...(record.config.runner ?? DEFAULT_PREVIEW_RUNNER), max_run_usd: 15 },
    };
    // Notes left for the planner, waiting for "Add features" to include them.
    record.feedback_queue.push({
      id: 'fb-2',
      ticket_id: 'T05',
      message: 'Let people pick a page range before exporting.',
      source: 'planning_chat',
      status: 'queued',
    });
    const spend = (usd: number) => {
      record.run_state.usage_by_model = {
        'claude-haiku-5-5': { ...emptyUsage(), cost_micro_usd: Math.round(usd * 1e6), dispatches: 12 },
      };
    };
    if (scenario === 'notstarted' || scenario === 'starting') {
      record.run_state.status = 'idle';
    } else if (scenario === 'building' || scenario === 'pausing') {
      record.run_state.status = 'running';
      record.run_state.pause_requested = scenario === 'pausing';
      record.run_state.updated_at_epoch_secs = now - 200;
      spend(4.82);
    } else if (scenario === 'usage') {
      record.run_state.status = 'running';
      for (const t of record.dag.tickets) {
        if (t.status === 'in_progress' || t.status === 'in_qa') t.status = 'queued';
      }
      const pair = { harness: 'claude', model: 'claude-haiku-5-5' };
      const resumeAt = now + 3600;
      const waiting = record.run_state.tickets['T05'];
      if (waiting) {
        waiting.waiting_for_usage = { ...pair, since_epoch_secs: now - 600, resume_at_epoch_secs: resumeAt };
      }
      record.run_state.waiting_for_usage = [
        {
          pair,
          since_epoch_secs: now - 600,
          resume_at_epoch_secs: resumeAt,
          next_probe_at_epoch_secs: resumeAt,
          reason: "You've hit your 5-hour limit",
          probes: 0,
          gave_up: false,
          tickets: ['T05'],
        },
      ];
      spend(6.1);
    } else if (scenario === 'paused') {
      record.run_state.status = 'paused';
      record.run_state.stopped = false;
      spend(4.82);
    } else if (scenario === 'finished') {
      for (const t of record.dag.tickets) t.status = 'verified';
      record.run_state.status = 'completed';
      // `&newwork=1`: a release was added to the finished project and nothing has started (a restart after "Add features").
      if (new URLSearchParams(window.location.search).get('newwork') === '1') {
        const base = record.dag.tickets[0];
        const fresh: Ticket = {
          ...structuredClone(base),
          id: 'T11',
          title: 'Sign a PDF with a drawn signature',
          status: 'queued',
          depends_on: [],
          implementation_state: 'make_it_red',
          worktree_branch: null,
          milestone_id: 'm4-signing',
        };
        record.dag.tickets.push(fresh);
        record.dag.milestones.push({
          id: 'm4-signing',
          version: 'v0.4.0',
          label: 'Signing',
          required_tickets: ['T11'],
          vision_e2e_passed: false,
          stable_git_tag: null,
          standup_review_artifact: null,
        });
        record.run_state.tickets['T11'] = {
          ticket_id: 'T11',
          status: 'queued',
          resolved_model: fresh.model_assignment.model,
          worktree_branch: null,
          worktree_path: null,
          context_tokens: 0,
          attempts: 0,
          escalation: null,
        };
        record.run_state.status = 'idle';
      }
      spend(11.37);
    }
  }
}

/**
 * Card scenarios (browser preview): `?preview=cards` shows every ticket card state at once
 * (done, active, needs you, stuck, waiting for usage, ready, after another ticket) and
 * `?preview=cardspaused` the same board with the run paused mid-step.
 */
if (!isTauriRuntime() && (previewScenario() === 'cards' || previewScenario() === 'cardspaused')) {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    const now = Math.floor(Date.now() / 1000);
    const paused = previewScenario() === 'cardspaused';
    const base = record.dag.tickets[0];
    const extra = (id: string, title: string, deps: string[], model: string): Ticket => ({
      ...structuredClone(base),
      id,
      title,
      status: 'queued',
      depends_on: deps,
      implementation_state: 'make_it_red',
      model_assignment: { ...base.model_assignment, model, user_override: false },
      worktree_branch: null,
      milestone_id: 'm1-core-viewer',
    });
    record.dag.tickets.push(
      extra('T08', 'Remember the last page you read in each file', [], 'claude-haiku-5-5'),
      extra('T09', 'Export a page range as images', ['T07'], 'claude-haiku-5-5'),
      extra('T10', 'Print the current page range to the system printer', [], 'claude-sonnet-5-5'),
    );
    for (const t of record.dag.tickets) {
      if (!record.run_state.tickets[t.id]) {
        record.run_state.tickets[t.id] = {
          ticket_id: t.id,
          status: t.status,
          resolved_model: t.model_assignment.model,
          worktree_branch: null,
          worktree_path: null,
          context_tokens: 0,
          attempts: 0,
          escalation: null,
        };
      }
    }
    // `&human=T08` hands one ticket to the person (the Details panel's "Your work").
    try {
      const human = new URLSearchParams(window.location.search).get('human');
      const mine = human ? record.dag.tickets.find((t) => t.id === human) : undefined;
      if (mine) {
        mine.assignee = 'human';
        // Its work folder is ready: the path shows in Details.
        const state = record.run_state.tickets[mine.id];
        if (state && new URLSearchParams(window.location.search).get('folder') === '1') {
          state.worktree_path = `${record.dag.project_id}/.prism/worktrees/${mine.id}`;
          state.status = 'awaiting_human';
          mine.status = 'awaiting_human';
        }
      }
    } catch {
      /* no URL, nothing to hand over */
    }
    // `&cost=1`: what the harnesses reported for T01's dispatches ($0.41) and for T04's so far.
    if (new URLSearchParams(window.location.search).get('cost') === '1') {
      record.run_state.tickets['T01'].cost_micro_usd = 410_000;
      record.run_state.tickets['T04'].cost_micro_usd = 130_000;
    }
    const t04 = record.dag.tickets.find((t) => t.id === 'T04');
    if (t04) {
      t04.description = 'Drag a **thumbnail** to move through the pages, and jump with the page box.';
      t04.acceptance_criteria = [
        '**Text selection** keeps working after a zoom',
        'Zooming to `200%` does not blur the page',
      ];
    }
    if (previewMarkdownOn() && t04) {
      t04.description = FIXTURE_PLACE;
      t04.acceptance_criteria = [FIXTURE_PLACE];
      record.run_state.needs_human = { ...(record.run_state.needs_human ?? {}), T07: FIXTURE_PLACE };
    }
    const t05 = record.run_state.tickets['T05'];
    t05.waiting_for_usage = {
      harness: 'claude',
      model: 'claude-haiku-5-5',
      since_epoch_secs: now - 600,
      resume_at_epoch_secs: now + 3600,
    };
    const t06 = record.dag.tickets.find((t) => t.id === 'T06');
    if (t06) {
      t06.status = 'awaiting_human';
      t06.implementation_state = 'review';
      record.run_state.tickets['T06'].status = 'awaiting_human';
      record.run_state.tickets['T06'].awaiting_approval = 'review';
    }
    const t10 = record.dag.tickets.find((t) => t.id === 'T10');
    if (t10) {
      const key = 'permission:cargo test --quiet';
      t10.status = 'awaiting_human';
      record.run_state.tickets['T10'].status = 'awaiting_human';
      record.run_state.tickets['T10'].awaiting_request = key;
      record.run_state.human_requests = {
        [key]: {
          key,
          kind: 'permission',
          title: 'An agent was refused `cargo test --quiet`',
          command: 'cargo test --quiet',
          tickets: ['T10'],
        },
      };
    }
    // `&replaced=1` replaces T09 with T08 and T10, and shows a late refusal on T08's card.
    if (previewReplaced()) {
      const t09 = record.dag.tickets.find((t) => t.id === 'T09');
      if (t09) t09.status = 'superseded';
      record.run_state.tickets['T09'].status = 'superseded';
    }
    record.run_state.status = paused ? 'paused' : 'running';
    record.run_state.stopped = false;
    record.run_state.updated_at_epoch_secs = now - 200;
  }
}

/** Browser preview, with `?preview=cards&replaced=1`: a replaced ticket with its replacements and a refused change. */
function previewReplaced(): boolean {
  try {
    return previewScenario() === 'cards' && new URLSearchParams(window.location.search).get('replaced') === '1';
  } catch {
    return false;
  }
}

if (!isTauriRuntime() && previewAcceptance()) {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    record.run_state.acceptance = {
      round: 2,
      phase: 'fixing',
      percent: 70,
      issues: [
        { id: 'A-01', severity: 'critical' },
        { id: 'A-02', severity: 'major' },
        { id: 'A-03', severity: 'major' },
        { id: 'A-04', severity: 'minor' },
      ],
      outcome: null,
    };
  }
}

/** A slice stopped because an agent was refused `cargo test --quiet` (preview). */
function addPreviewPermissionRequest() {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (!record) return;
  const key = 'permission:cargo test --quiet';
  const ticket = record.dag.tickets.find((t) => t.id === 'T05');
  const ticketState = record.run_state.tickets['T05'];
  if (ticket && ticketState) {
    ticket.status = 'awaiting_human';
    ticketState.status = 'awaiting_human';
    ticketState.awaiting_request = key;
  }
  record.run_state.human_requests = {
    [key]: {
      key,
      kind: 'permission',
      title: 'An agent was refused `cargo test --quiet`',
      command: 'cargo test --quiet',
      tickets: ['T05'],
    },
  };
}

if (!isTauriRuntime() && typeof window !== 'undefined') {
  (window as unknown as { __prismPreviewDisk?: unknown }).__prismPreviewDisk = {
    read: (path: string) => getBrowserWorkspace().files[path]?.content ?? null,
    write: (path: string, content: string) => {
      const files = getBrowserWorkspace().files;
      files[path] = { relative_path: path, language: files[path]?.language ?? 'markdown', content };
    },
    remove: (path: string) => {
      delete getBrowserWorkspace().files[path];
    },
  };
}

/** `?preview=permission`: the request is there from the start. Tests can also add it later. */
if (!isTauriRuntime() && previewScenario() === 'permission') {
  addPreviewPermissionRequest();
}
if (!isTauriRuntime() && typeof window !== 'undefined') {
  (window as unknown as { __PRISM_PREVIEW_ADD_REQUEST?: () => void }).__PRISM_PREVIEW_ADD_REQUEST =
    addPreviewPermissionRequest;
}

/**
 * `?preview=needs`: one request of every kind at once, for the Needs-you panel (an approval, a
 * turn to build, a decision, a missing prerequisite, a stuck ticket, a failed milestone and a
 * refused command).
 */
/** `?preview=noplan`: the project exists but its plan has no tickets yet (the empty board, Timeline and Coverage). */
if (!isTauriRuntime() && previewScenario() === 'noplan') {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    record.dag.tickets = [];
    record.dag.milestones = [];
    record.run_state.events = [];
    record.run_state.tickets = {};
    // A project with no plan yet has no changes either, so the drawer's Changes tab shows its empty state.
    record.git_report = { ...record.git_report, status_entries: [], diff_files: [] };
  }
}

if (!isTauriRuntime() && (previewScenario() === 'needs' || previewScenario() === 'packs')) {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    const now = Math.floor(Date.now() / 1000);
    const base = record.dag.tickets[0];
    const extra = (id: string, title: string): Ticket => ({
      ...structuredClone(base),
      id,
      title,
      status: 'awaiting_human',
      depends_on: [],
      model_assignment: { ...base.model_assignment, user_override: false },
      worktree_branch: null,
      milestone_id: 'm1-core-viewer',
    });
    record.dag.tickets.push(
      extra('T08', 'Remember the last page you read'),
      extra('T09', 'Print a page range'),
    );
    for (const t of record.dag.tickets) {
      if (!record.run_state.tickets[t.id]) {
        record.run_state.tickets[t.id] = {
          ticket_id: t.id,
          status: t.status,
          resolved_model: t.model_assignment.model,
          worktree_branch: null,
          worktree_path: null,
          context_tokens: 0,
          attempts: 0,
          escalation: null,
        };
      }
    }
    const park = (id: string, request?: string) => {
      const t = record.dag.tickets.find((x) => x.id === id);
      if (t) t.status = 'awaiting_human';
      const ts = record.run_state.tickets[id];
      if (ts) {
        ts.status = 'awaiting_human';
        if (request) ts.awaiting_request = request;
      }
    };
    // Approval gate on T03; T08 waits for you to build it.
    park('T03');
    record.run_state.tickets['T03'].awaiting_approval = 'review';
    if (previewScenario() === 'packs') {
      record.run_state.pack_alerts = {
        sv: {
          pack: 'sv',
          kind: 'pack_needs_approval',
          version: '0.1.0',
          detail: '~/.local/share/prism/packs/sv',
          since_epoch_secs: now - 60,
        },
      };
    }
    park('T08');
    // A decision (T05), a missing prerequisite (T06) and a refused command (T09).
    park('T05', 'decision:db');
    park('T06', 'environment:tool');
    park('T09', 'permission:cargo test --quiet');
    record.run_state.human_requests = {
      'decision:db': {
        key: 'decision:db',
        kind: 'decision',
        title: 'Which database should the notes use?',
        tickets: ['T05'],
      },
      'environment:tool': {
        key: 'environment:tool',
        kind: 'environment',
        title: 'Tesseract is not installed on this computer',
        tickets: ['T06'],
      },
      'permission:cargo test --quiet': {
        key: 'permission:cargo test --quiet',
        kind: 'permission',
        title: 'An agent was refused `cargo test --quiet`',
        command: 'cargo test --quiet',
        tickets: ['T09'],
      },
    };
    // T07 is stuck for a person; the second milestone failed its try-out.
    const stuck = record.dag.tickets.find((x) => x.id === 'T07');
    if (stuck) stuck.status = 'blocked';
    record.run_state.needs_human = {
      T07: 'Its checks failed 3 times in a row and the planner could not find the cause.',
      'milestone:m2-navigation-search': 'The try-out found a page that does not open.',
    };
    record.run_state.status = 'running';
    record.run_state.updated_at_epoch_secs = now - 100;
  }
}

/** `?preview=scopenarrow`: one ticket waits on a "scope too narrow" request. */
if (!isTauriRuntime() && previewScenario() === 'scopenarrow') {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    const key = 'scope:T05';
    const ticket = record.dag.tickets.find((t) => t.id === 'T05');
    const ts = record.run_state.tickets['T05'];
    if (ticket && ts) {
      ticket.status = 'awaiting_human';
      ts.status = 'awaiting_human';
      ts.awaiting_request = key;
    }
    record.run_state.human_requests = {
      [key]: {
        key,
        kind: 'scope',
        title: 'T05 needs files outside its scope "usb"',
        command: 'fs/ext4',
        tickets: ['T05'],
        scope: 'usb',
        paths: ['fs/ext4', 'include/net/tcp.h'],
        tier: 'change',
      },
    };
    record.run_state.status = 'running';
  }
}

/**
 * `?preview=promotion`: T05 waits for a person to approve a stronger model, T06 failed its gate
 * three times in a row; both list their runs with saved logs.
 */
if (!isTauriRuntime() && previewScenario() === 'promotion') {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    const log = (ticket: string, name: string, text: string) => {
      const path = `.prism/state/logs/${ticket}/${name}.log`;
      record.files[path] = { relative_path: path, language: 'plaintext', content: text };
      return path;
    };
    const block = (id: string, kind: string, reason: string, runs: StepRun[]) => {
      const ticket = record.dag.tickets.find((t) => t.id === id);
      const ts = record.run_state.tickets[id];
      if (!ticket || !ts) return;
      ticket.status = 'blocked';
      ts.status = 'blocked';
      ts.escalation = { ticket_id: id, kind, target_planning_state: null, reason, resolved: false, resolution_note: null };
      ts.runs = runs;
    };
    block(
      'T05',
      'promotion',
      "Promote T05 to claude-sonnet? Why: the agent reports the same failure as last time (the agent reports the same gate failure 2 rounds in a row). Approving runs 'Implement' again on claude / claude-sonnet (now claude / claude-haiku) in a fresh session, and the rest of the ticket stays there. One more pass is estimated at $0.42, with $3.10 left under the run's spending cap. Declining keeps the model and the normal path.",
      [
        { state_id: 'implement', round: 1, model: 'claude-haiku', result: 'advance', log: log('T05', 'implement-1-agent', 'Implemented the search index.\n{"signal":"advance","summary":"index built"}\n') },
        { state_id: 'gate', round: 1, model: 'commands', result: 'failed', command: 'npm test', exit_code: 1, failed: true },
        { state_id: 'implement', round: 2, model: 'claude-haiku', result: 'advance', log: log('T05', 'implement-2-agent', 'Fixed the tokenizer.\n{"signal":"advance","summary":"tokenizer fixed","same_failure_as_last":true}\n') },
      ],
    );
    record.run_state.tickets['T05'].pending_promotion = {
      trigger: 'same_failure',
      from_pair: { harness: 'claude', model: 'claude-haiku' },
      to_pair: { harness: 'claude', model: 'claude-sonnet' },
      state_id: 'implement',
    };
    block(
      'T06',
      'spiral',
      "'Gate' failed 3 times in a row for T06; PRISM stopped it instead of starting another round.\n- Round 1: `npm test`, exit code 1\n- Round 2: `npm test`, exit code 1\n- Round 3: `npm test`, exit code 1, log `.prism/state/logs/T06/required-command-1.log`",
      [1, 2, 3].flatMap((round) => [
        { state_id: 'implement', round, model: 'claude-haiku', result: 'advance', log: log('T06', `implement-${round}-agent`, `Round ${round} of the OCR fix.\n`) },
        { state_id: 'gate', round, model: 'commands', result: 'failed', command: 'npm test', exit_code: 1, failed: true },
      ]),
    );
    record.run_state.status = 'running';
  }
}

/** `?preview=spendcap`: the run paused at its spending cap, with a proposal and an open request. */
if (!isTauriRuntime() && previewScenario() === 'spendcap') {
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record) {
    const now = Math.floor(Date.now() / 1000);
    record.config = { ...record.config, runner: { ...(record.config.runner ?? DEFAULT_PREVIEW_RUNNER), max_run_usd: 10 } };
    record.run_state.status = 'paused';
    record.run_state.usage_by_model = { 'claude-haiku-5-5': { ...emptyUsage(), cost_micro_usd: 10_400_000, dispatches: 40 } };
    record.run_state.events = [
      ...record.run_state.events,
      {
        timestamp_epoch_secs: now,
        ticket_id: null,
        milestone_id: null,
        event_type: 'spend_cap',
        state: null,
        model: null,
        command: null,
        exit_code: null,
        tokens: null,
        message: 'The run is paused: it has spent $10.40 and `[runner] max_run_usd` is $10.00.',
      },
    ];
    record.budget_state = {
      proposal: previewProposal(),
      requests: [
        {
          id: 'BR-1',
          proposed_usd: 30,
          reason: 'The OCR tickets need more retries than planned.',
          requested_by: 'implement',
          created_epoch_secs: now,
          status: 'pending',
        },
      ],
    };
  }
}

function getBrowserWorkspace(workspaceRoot?: string): BrowserWorkspaceRecord {
  const key = workspaceRoot && browserWorkspaces.has(workspaceRoot)
    ? workspaceRoot
    : activeBrowserWorkspaceRoot;
  const record = browserWorkspaces.get(key);
  if (!record) {
    throw new Error(`Unknown workspace: ${key}`);
  }
  return record;
}

function buildBrowserModelCatalog(record: BrowserWorkspaceRecord): ModelCatalog {
  const modelsCfg = record.config.models ?? createDefaultModelsConfig();
  const discovered =
    record.model_cache.discovered_models.length > 0
      ? record.model_cache.discovered_models
      : configuredFallbackModels(record.config);
  const effective_models = computeEffectiveModelPool(modelsCfg, discovered);
  return {
    harness: record.config.harness.active,
    discovered_models: [...discovered],
    effective_models,
    aliases: computeActiveAliases(modelsCfg, effective_models),
    allowed: [...modelsCfg.allowed],
    denied: [...modelsCfg.denied],
    endpoints: Object.keys(modelsCfg.endpoints).sort(),
    verified: record.model_cache.verified,
    from_cache: record.model_cache.from_cache,
    updated_at_epoch_secs: record.model_cache.updated_at_epoch_secs,
    warnings: [...record.model_cache.warnings],
  };
}

function buildBrowserSnapshot(record: BrowserWorkspaceRecord): WorkspaceSnapshot {
  const waves = computeParallelWaves(record.dag);
  const readyTicketIds = computeReadyTicketIds(record.dag);
  const stableMilestone = [...record.dag.milestones]
    .reverse()
    .find((m) => m.vision_e2e_passed && m.stable_git_tag);
  const catalog = buildBrowserModelCatalog(record);

  return {
    workspace_root: record.workspace_root,
    dag_path: '.prism/tickets-dag.json',
    dag: structuredClone(record.dag),
    waves,
    ready_ticket_ids: readyTicketIds,
    launch_mode: record.launch_mode,
    active_stable_tag: stableMilestone?.stable_git_tag ?? null,
    config: {
      active_harness: record.config.harness.active,
      default_planning_model: record.config.planning.default_model,
      default_execution_model: record.config.planning.default_execution_model,
      theme: record.config.ui.theme,
      chrome_budget_px: record.config.ui.chrome_budget_px,
      available_models: catalog.effective_models,
      model_aliases: catalog.aliases,
      models_verified: catalog.verified,
      models_from_cache: catalog.from_cache,
      models_updated_at_epoch_secs: catalog.updated_at_epoch_secs,
      model_probe_warnings: catalog.warnings,
      context_limits: structuredClone(record.config.context_limits),
      standup_review: structuredClone(
        record.config.standup_review ?? {
          enabled: false,
          tts_engine: 'kokoro',
          tts_voice: 'af_heart',
          output_dir: '.prism/reviews',
          require_all_milestone_slices: true,
        },
      ),
    },
    feedback_queue: structuredClone(record.feedback_queue),
  };
}

function summarizeBrowserWorkspace(record: BrowserWorkspaceRecord): WorkspaceSummary {
  const total = record.dag.tickets.length;
  const verified = record.dag.tickets.filter((t) => t.status === 'verified').length;
  let active_phase = 'Planning';
  if (total > 0 && verified === total) {
    active_phase = 'Verified';
  } else if (record.dag.tickets.some((t) => t.status === 'in_qa')) {
    active_phase = 'QA & Verification';
  } else if (record.dag.tickets.some((t) => t.status === 'in_progress')) {
    active_phase = 'Implementation';
  }
  return {
    workspace_root: record.workspace_root,
    project_id: record.dag.project_id,
    project_name: record.dag.project_name,
    active_phase,
    verified_tickets: verified,
    total_tickets: total,
    last_modified_epoch_secs: record.last_modified_epoch_secs,
    active_harness: record.config.harness.active,
    is_active: record.workspace_root === activeBrowserWorkspaceRoot,
  };
}

/**
 * Preview only: the browser tests set `window.__PRISM_PREVIEW_DELAY_MS` so the mock answers
 * slowly enough for a busy state to be seen. Unset, nothing waits.
 */
async function previewDelay(): Promise<void> {
  const ms = Number((window as unknown as { __PRISM_PREVIEW_DELAY_MS?: number }).__PRISM_PREVIEW_DELAY_MS ?? 0);
  if (ms > 0) await new Promise((resolve) => setTimeout(resolve, ms));
}

export async function loadDagWorkspace(
  dagPath?: string,
  workspaceRoot?: string,
): Promise<WorkspaceSnapshot> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSnapshot>('load_dag_workspace', {
      dagPath: dagPath ?? null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (previewReadsFail()) throw new Error('The project folder cannot be read.');
  await previewDelay();
  // `?preview=reopen-last`: the folder the app starts in has no project, so the last project reopens.
  if (previewScenario() === 'reopen-last' && !workspaceRoot && !previewStartupLoadFailed) {
    previewStartupLoadFailed = true;
    throw new Error(previewFolderProblem('/home/demo/no-project') ?? 'no project');
  }
  return buildBrowserSnapshot(getBrowserWorkspace(workspaceRoot));
}

let previewStartupLoadFailed = false;

export async function listWorkspaces(): Promise<WorkspaceSummary[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummary[]>('list_workspaces');
  }
  // `?preview=noprojects`: nothing is listed on Your projects.
  if (previewScenario() === 'noprojects') return [];
  return [...browserWorkspaces.values()].map(summarizeBrowserWorkspace);
}

export async function listOpenWorkspaces(): Promise<WorkspaceSummary[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummary[]>('list_workspaces');
  }
  return [...browserWorkspaces.values()]
    .filter((w) => w.is_open)
    .map(summarizeBrowserWorkspace);
}

/**
 * Browser preview only: folders named `...no-project...` have no ticket DAG and folders named
 * `...broken-project...` have an invalid one, with the same messages the desktop app reports.
 */
function previewFolderProblem(workspaceRoot: string): string | null {
  const dagFile = `${workspaceRoot.replace(/\/+$/, '')}/.prism/tickets-dag.json`;
  if (workspaceRoot.includes('no-project') || previewFolderGone(workspaceRoot)) {
    return `failed to read ticket DAG file '${dagFile}': No such file or directory (os error 2)`;
  }
  if (workspaceRoot.includes('broken-project')) {
    return `failed to parse ticket DAG file '${dagFile}': expected value at line 1 column 1`;
  }
  return null;
}

/** The configuration a folder with no project yet starts from: the core's Claude-first starter. */
function createStarterConfig(): PrismConfig {
  const cfg = createDefaultConfig();
  cfg.harness.active = STARTER_HARNESS;
  cfg.planning.default_model = STARTER_PLANNING_MODEL;
  cfg.planning.default_execution_model = STARTER_EXECUTION_MODEL;
  cfg.models = { ...createDefaultModelsConfig(), aliases: {}, endpoints: {} };
  cfg.context_limits = { default: 100000 };
  return cfg;
}

/** The folder dialogs open in: the person's Documents folder (their home when there is none). */
export async function defaultProjectsFolder(): Promise<string> {
  if (isTauriRuntime()) return invoke<string>('default_projects_folder');
  return '/workspace';
}

/**
 * Look at a folder before doing anything with it (what is in it, whether it is a PRISM project).
 * In the browser preview the answer comes from words in the path: `prism-project`, `git-repo`,
 * `non-empty`, `readonly`, `missing`, `newer-format`; any other path is an empty folder.
 */
export async function inspectFolder(path: string): Promise<FolderInspection> {
  if (isTauriRuntime()) return invoke<FolderInspection>('inspect_folder', { path });
  previewFail('inspect_folder');
  const base = { exists: true, writable: true, empty: false, is_git_repo: false, is_prism_project: false };
  if (/missing/.test(path)) return { ...base, exists: false, empty: false };
  if (/readonly/.test(path)) {
    return { ...base, writable: false, problem: `PRISM cannot write to ${path}.` };
  }
  if (/newer-format/.test(path)) {
    return {
      ...base,
      is_prism_project: true,
      is_git_repo: true,
      format_problem: 'This project was made by a newer PRISM (format 99). Update PRISM to open it.',
    };
  }
  if (/prism-project/.test(path)) {
    return {
      ...base,
      is_prism_project: true,
      is_git_repo: true,
      prism_summary: { name: 'Folio', tickets_total: 4, tickets_done: 2, milestones: 1 },
    };
  }
  if (/git-repo/.test(path)) return { ...base, is_git_repo: true };
  if (/non-empty/.test(path)) return { ...base };
  return { ...base, empty: true };
}

// ---- Start from a GitHub repository ----

/** A clone that did not finish, with the reason as a kind the window words for the person. */
export class CloneFailure extends Error {
  kind: CloneErrorKind;
  constructor(kind: CloneErrorKind, message: string) {
    super(message);
    this.kind = kind;
  }
}

function asCloneFailure(err: unknown): CloneFailure {
  if (err instanceof CloneFailure) return err;
  if (err && typeof err === 'object' && 'kind' in err && 'message' in err) {
    const e = err as { kind: CloneErrorKind; message: string };
    return new CloneFailure(e.kind, e.message);
  }
  return new CloneFailure('other', err instanceof Error ? err.message : String(err));
}

/**
 * Browser preview, for tests: `window.__PRISM_PREVIEW_GITHUB = { gh, repos, clone }` stands in for
 * the backend. `clone` is `{ path?, error?: { kind, message }, hold?: boolean }`; `hold` keeps the
 * clone running (with progress) until it is cancelled.
 */
interface PreviewGithub {
  gh?: GhStatus;
  repos?: GhRepo[];
  reposError?: string;
  clone?: { path?: string; error?: { kind: CloneErrorKind; message: string }; hold?: boolean };
}
function previewGithub(): PreviewGithub {
  if (typeof window === 'undefined') return {};
  return (window as unknown as { __PRISM_PREVIEW_GITHUB?: PreviewGithub }).__PRISM_PREVIEW_GITHUB ?? {};
}

/** The same rules as the backend's `validate_repo_url`, for the browser preview. */
function previewValidateRepoUrl(url: string): RepoUrlInfo {
  const bad = (m: string) => new CloneFailure('invalid_url', m);
  if (!url) throw bad('Enter the repository address.');
  if (url.startsWith('-')) throw bad('That does not look like a repository address.');
  if (/[\s\u0000-\u001f]/.test(url)) throw bad('The address has spaces or line breaks in it. Paste just the address.');
  if (url.includes('::')) throw bad('That kind of address is not allowed. Use an https:// or git@ address.');
  let rest = '';
  const https = /^https:\/\/([^/@]+)\/(.+)$/i.exec(url);
  const ssh = /^ssh:\/\/(?:[^/@]+@)?([^/]+)\/(.+)$/i.exec(url);
  const scp = /^[A-Za-z0-9._-]+@([A-Za-z0-9.-]+):(.+)$/.exec(url);
  if (/^https:\/\/[^/]*@/i.test(url)) {
    throw bad('Do not put a user name or password in the address. PRISM uses the sign-in your git or GitHub setup already has.');
  }
  const m = https ?? ssh ?? scp;
  if (!m) throw bad('That does not look like a repository address. Try https://github.com/owner/repository.');
  rest = m[2];
  const segs = rest.replace(/^\/+|\/+$/g, '').split('/');
  if (segs.some((s) => !s || s === '.' || s === '..')) {
    throw bad('That address does not name a repository. It should end in owner/repository.');
  }
  const repo = segs[segs.length - 1].replace(/\.git$/, '');
  if (!repo) throw bad('That address does not name a repository. It should end in owner/repository.');
  const display = segs.length >= 2 ? `${segs[segs.length - 2]}/${repo}` : repo;
  return { display_name: display, folder_name: repo.replace(/[^A-Za-z0-9._-]/g, '-'), url };
}

/** Check a repository address (the backend decides on the desktop). Throws `CloneFailure`. */
export async function validateRepoUrl(url: string): Promise<RepoUrlInfo> {
  if (isTauriRuntime()) {
    try {
      return await invoke<RepoUrlInfo>('validate_repo_url', { url });
    } catch (err) {
      throw asCloneFailure(err);
    }
  }
  return previewValidateRepoUrl(url);
}

let previewCloneCancelled = false;

// ---- Scopes ------------------------------------------------------------------------------

/** The scopes of the open project (or of `workspaceRoot`), with why queued tickets wait. */
export async function listScopes(workspaceRoot?: string): Promise<ScopeList> {
  if (isTauriRuntime()) return invoke<ScopeList>('list_scopes', { workspaceRoot: workspaceRoot ?? null });
  return previewScopeList(workspaceRoot ?? primaryWorkspaceRoot);
}

export async function getScope(id: string, workspaceRoot?: string): Promise<ScopeView> {
  if (isTauriRuntime()) return invoke<ScopeView>('get_scope', { id, workspaceRoot: workspaceRoot ?? null });
  return previewScopeGet(workspaceRoot ?? primaryWorkspaceRoot, id);
}

/** One level of the repository's last commit: the folders and files directly under `dir`. */
export async function scopeTree(dir: string, workspaceRoot?: string): Promise<ScopeTreeNode[]> {
  if (isTauriRuntime()) return invoke<ScopeTreeNode[]>('scope_tree', { dir, workspaceRoot: workspaceRoot ?? null });
  await new Promise((r) => setTimeout(r, 10));
  return previewTree(dir);
}

/** Folders whose names match the words. No model is called. */
export async function suggestScope(text: string, workspaceRoot?: string): Promise<ScopeSuggestion[]> {
  if (isTauriRuntime()) return invoke<ScopeSuggestion[]>('suggest_scope', { text, workspaceRoot: workspaceRoot ?? null });
  return previewSuggest(text);
}

/** Write a scope file. A refused scope throws a plain sentence. */
export async function saveScope(
  scope: Scope,
  isNew: boolean,
  workspaceRoot?: string,
): Promise<{ notes: string[] }> {
  if (isTauriRuntime()) {
    return invoke<{ notes: string[] }>('save_scope', { scope, isNew, workspaceRoot: workspaceRoot ?? null });
  }
  return previewSave(workspaceRoot ?? primaryWorkspaceRoot, scope, isNew);
}

export async function setScopeEnabled(id: string, on: boolean, workspaceRoot?: string): Promise<void> {
  if (isTauriRuntime()) {
    await invoke<void>('set_scope_enabled', { id, on, workspaceRoot: workspaceRoot ?? null });
    return;
  }
  previewSetEnabled(workspaceRoot ?? primaryWorkspaceRoot, id, on);
}

export async function removeScope(id: string, workspaceRoot?: string): Promise<void> {
  if (isTauriRuntime()) {
    await invoke<void>('remove_scope', { id, workspaceRoot: workspaceRoot ?? null });
    return;
  }
  previewRemove(workspaceRoot ?? primaryWorkspaceRoot, id);
}

/** Try the scope's checks in a temporary folder; `onStep` hears each command start and end. */
export async function checkScope(
  id: string,
  onStep: (event: ScopeCheckEvent) => void,
  workspaceRoot?: string,
): Promise<ScopeCheckReport> {
  if (isTauriRuntime()) {
    const unlisten = await listen<ScopeCheckEvent>('scope-check-progress', (e) => {
      if (e.payload.scope === id) onStep(e.payload);
    });
    try {
      return await invoke<ScopeCheckReport>('check_scope', { id, workspaceRoot: workspaceRoot ?? null });
    } finally {
      unlisten();
    }
  }
  return previewCheck(workspaceRoot ?? primaryWorkspaceRoot, id, onStep);
}

/** How many files a folder's repository holds and whether it is too large to plan as a whole. */
export async function repoScopeNeed(path: string): Promise<ScopeNeed> {
  if (isTauriRuntime()) return invoke<ScopeNeed>('repo_scope_need', { path });
  return previewNeed(path);
}

if (!isTauriRuntime()) {
  bindPreviewTickets((root) => browserWorkspaces.get(root)?.dag.tickets ?? []);
  // `?preview=scopes`: the sample project already works in two scopes.
  if (previewScenario() === 'scopes') {
    const record = browserWorkspaces.get(primaryWorkspaceRoot);
    if (record) {
      const tag: Record<string, string> = { T01: 'ext4', T02: 'ext4', T05: 'ext4', T03: 'usb-serial', T04: 'usb-serial', T06: 'usb-serial', T07: 'usb-serial' };
      for (const t of record.dag.tickets) t.scope = tag[t.id] ?? null;
      for (const m of record.dag.milestones) m.scope = m.id === 'm1-core-viewer' ? 'ext4' : 'usb-serial';
    }
    seedPreviewScopes(primaryWorkspaceRoot, [
      {
        id: 'ext4',
        name: 'ext4 fast commit',
        description: 'The journal code that replays fast commits.',
        change: ['fs/ext4'],
        read: ['include/linux'],
        checks: { ticket: ['make fs/ext4/ W=1'], milestone: ['make fs/ext4/ C=1'] },
      },
      {
        id: 'usb-serial',
        name: 'USB serial drivers',
        description: 'Drivers that make USB adapters show up as serial ports.',
        change: ['drivers/usb/serial'],
        read: ['drivers/tty', 'drivers/usb/core', 'include/linux/usb'],
        build: ['scripts'],
        checks: { setup: ['make defconfig'], ticket: ['make M=drivers/usb/serial W=1', 'scripts/checkpatch.pl --strict -g {base}..HEAD'] },
      },
    ]);
  }
}

/**
 * Copy a repository into `parentDir/folderName`. `onProgress` hears each step. Resolves to the
 * new folder; throws `CloneFailure` otherwise (kind `cancelled` after `cancelClone`).
 */
export async function cloneRepository(
  url: string,
  parentDir: string,
  folderName: string | undefined,
  onProgress: (event: CloneProgressEvent) => void,
  partial = false,
): Promise<{ path: string }> {
  if (isTauriRuntime()) {
    const unlisten = await listen<CloneProgressEvent>('clone-progress', (e) => onProgress(e.payload));
    try {
      return await invoke<{ path: string }>('clone_repository', {
        url,
        parentDir,
        folderName: folderName || null,
        partial,
      });
    } catch (err) {
      throw asCloneFailure(err);
    } finally {
      unlisten();
    }
  }
  const cfg = previewGithub().clone ?? {};
  previewCloneCancelled = false;
  previewClones.push({ url, partial });
  onProgress({ phase: 'Starting', percent: null });
  onProgress({ phase: 'Receiving objects', percent: 40 });
  if (cfg.hold) {
    while (!previewCloneCancelled) await new Promise((r) => setTimeout(r, 30));
    throw new CloneFailure('cancelled', 'The copy was cancelled.');
  }
  await new Promise((r) => setTimeout(r, 30));
  if (cfg.error) throw new CloneFailure(cfg.error.kind, cfg.error.message);
  onProgress({ phase: 'Done', percent: 100 });
  return { path: cfg.path ?? `${parentDir.replace(/[\\/]+$/, '')}/${folderName || validateRepoUrlName(url)}` };
}

/** Browser preview: what the copy step was asked for (`window.__prismPreviewClones`). */
const previewClones: { url: string; partial: boolean }[] = [];
if (typeof window !== 'undefined') {
  (window as unknown as { __prismPreviewClones?: unknown }).__prismPreviewClones = previewClones;
}

function validateRepoUrlName(url: string): string {
  try {
    return previewValidateRepoUrl(url).folder_name;
  } catch {
    return 'repo';
  }
}

export async function cancelClone(): Promise<void> {
  if (isTauriRuntime()) {
    await invoke<void>('cancel_clone');
    return;
  }
  previewCloneCancelled = true;
}

/** Is the `gh` tool installed and signed in? */
export async function ghStatus(): Promise<GhStatus> {
  if (isTauriRuntime()) return invoke<GhStatus>('gh_status');
  return previewGithub().gh ?? { installed: false, signed_in: false };
}

/** The signed-in person's repositories, narrowed by `query` when given. */
export async function listGithubRepos(query?: string): Promise<GhRepo[]> {
  if (isTauriRuntime()) return invoke<GhRepo[]>('list_github_repos', { query: query ?? null });
  const cfg = previewGithub();
  if (cfg.reposError) throw new Error(cfg.reposError);
  const q = (query ?? '').trim().toLowerCase();
  return (cfg.repos ?? []).filter(
    (r) => !q || r.nameWithOwner.toLowerCase().includes(q) || (r.description ?? '').toLowerCase().includes(q),
  );
}

export async function openWorkspace(workspaceRoot: string): Promise<WorkspaceSnapshot> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSnapshot>('open_workspace', { workspaceRoot });
  }
  previewFail('open_workspace');
  await previewDelay();
  const problem = previewFolderProblem(workspaceRoot);
  if (problem) throw new Error(problem);
  // The project is remembered: first in Your projects.
  previewForgotten.delete(workspaceRoot);
  previewRecentPaths = [workspaceRoot, ...previewRecentPaths.filter((p) => p !== workspaceRoot)];
  const existing = browserWorkspaces.get(workspaceRoot);
  if (existing) {
    existing.is_open = true;
    activeBrowserWorkspaceRoot = workspaceRoot;
    return buildBrowserSnapshot(existing);
  }
  // Allow opening an arbitrary local folder path in browser preview mode
  const slug = workspaceRoot
    .split('/')
    .filter(Boolean)
    .pop()
    ?.toLowerCase()
    .replace(/[^a-z0-9-]+/g, '-') || 'local-project';
  const name = slug
    .split('-')
    .map((s) => s.charAt(0).toUpperCase() + s.slice(1))
    .join(' ');
  const dag: TicketDag = {
    project_id: slug,
    project_name: name,
    architectural_layers: ['Core', 'UI'],
    output_layers: ['UI'],
    tickets: [
      {
        id: 'T01',
        title: `${name} first ticket`,
        description: 'Bootstrap project skeleton and smoke test.',
        status: 'queued',
        depends_on: [],
        layers_impacted: ['Core', 'UI'],
        implementation_state: 'make_it_red',
        model_assignment: {
          model: 'claude-haiku',
          rationale: 'Smallest-model-first default.',
          user_override: false,
          context_tokens: 12000,
        },
        worktree_branch: null,
        milestone_id: 'm1',
      },
    ],
    milestones: [
      {
        id: 'm1',
        version: 'v0.1.0',
        label: 'Initial Slice',
        required_tickets: ['T01'],
        vision_e2e_passed: false,
        stable_git_tag: null,
      },
    ],
  };
  const newCfg = createDefaultConfig();
  const record: BrowserWorkspaceRecord = {
    workspace_root: workspaceRoot,
    dag,
    config: newCfg,
    model_cache: createInitialModelCache(newCfg),
    launch_mode: 'stable',
    feedback_queue: [],
    agent_specs: defaultAgentSpecs(),
    files: makeDefaultFiles(name, dag),
    git_report: {
      branch: 'main',
      status_entries: [],
      diff_files: [],
      stable_tags: [],
    },
    run_state: createInitialRunState(dag, newCfg),
    last_modified_epoch_secs: Math.floor(Date.now() / 1000),
    is_open: true,
  };
  browserWorkspaces.set(workspaceRoot, record);
  activeBrowserWorkspaceRoot = workspaceRoot;
  return buildBrowserSnapshot(record);
}

export async function createProjectWorkspace(
  request: CreateProjectRequest,
): Promise<WorkspaceSnapshot> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSnapshot>('create_project_workspace', { request });
  }
  await previewDelay();
  previewFail('create_project_workspace');
  // Preview only: lets the browser tests see what the wizard sent.
  (window as unknown as { __prismPreviewLastCreate?: CreateProjectRequest }).__prismPreviewLastCreate =
    structuredClone(request);
  const cfg = createDefaultConfig();
  cfg.harness.active = request.harness;
  cfg.harness.skills = [...request.skills];
  cfg.harness.mcp_servers = [...request.mcp_servers];
  cfg.planning.default_model = request.planning_model;
  cfg.planning.generic_prompt_due_diligence = request.generic_prompt_due_diligence;
  if (request.run_cap_usd != null) {
    cfg.runner = { ...DEFAULT_PREVIEW_RUNNER, ...(cfg.runner ?? {}), max_run_usd: request.run_cap_usd };
  }

  const files = makeDefaultFiles(request.project_name, request.dag);
  files['docs/PRD.md'] = {
    relative_path: 'docs/PRD.md',
    language: 'markdown',
    content: request.prd_markdown,
  };

  const record: BrowserWorkspaceRecord = {
    workspace_root: request.workspace_root,
    dag: structuredClone(request.dag),
    config: cfg,
    model_cache: createInitialModelCache(cfg),
    launch_mode: 'stable',
    feedback_queue: [],
    agent_specs: defaultAgentSpecs(),
    files,
    git_report: {
      branch: 'main',
      status_entries: [
        { code: 'A', path: 'prism.config.toml' },
        { code: 'A', path: '.prism/tickets-dag.json' },
        { code: 'A', path: 'docs/PRD.md' },
      ],
      diff_files: [],
      stable_tags: [],
    },
    run_state: createInitialRunState(structuredClone(request.dag), cfg),
    last_modified_epoch_secs: Math.floor(Date.now() / 1000),
    is_open: true,
    budget_state: { proposal: request.budget ?? null, requests: [] },
  };
  browserWorkspaces.set(request.workspace_root, record);
  activeBrowserWorkspaceRoot = request.workspace_root;
  return buildBrowserSnapshot(record);
}

export async function loadFullConfig(workspaceRoot?: string): Promise<PrismConfig> {
  if (isTauriRuntime()) {
    return invoke<PrismConfig>('load_full_config', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (workspaceRoot && previewFolderProblem(workspaceRoot)) return createStarterConfig();
  return structuredClone(getBrowserWorkspace(workspaceRoot).config);
}

/** Browser preview: prism.config.toml carries the saved `[design]` section, as the real file does. */
function writePreviewDesignSection(record: BrowserWorkspaceRecord, config: PrismConfig) {
  const file = record.files['prism.config.toml'];
  if (!file || !config.design) return;
  const section = `[design]\nsystem = ${JSON.stringify(config.design.system)}\nphone = ${config.design.phone}\n`;
  const without = file.content.replace(/^\[design\]\n(?:(?!\[).*\n?)*/m, '').replace(/\n+$/, '\n');
  file.content = `${without}\n${section}`;
}

export async function saveFullConfig(
  config: PrismConfig,
  workspaceRoot?: string,
): Promise<WorkspaceSnapshot> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSnapshot>('save_full_config', {
      config,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  await previewDelay();
  // Tests: `window.__PRISM_PREVIEW_SAVE_ERROR = 'text'` makes the next saves fail with that text.
  const failure = (window as unknown as { __PRISM_PREVIEW_SAVE_ERROR?: string }).__PRISM_PREVIEW_SAVE_ERROR;
  if (failure) throw new Error(failure);
  const record = getBrowserWorkspace(workspaceRoot);
  record.config = structuredClone(config);
  writePreviewDesignSection(record, config);
  const configured = configuredFallbackModels(record.config);
  record.model_cache = {
    ...record.model_cache,
    discovered_models: [
      ...new Set([...record.model_cache.discovered_models, ...configured]),
    ].sort(),
  };
  record.last_modified_epoch_secs = Math.floor(Date.now() / 1000);
  return buildBrowserSnapshot(record);
}

export async function listAgentSpecs(workspaceRoot?: string): Promise<AgentSpecFile[]> {
  if (isTauriRuntime()) {
    return invoke<AgentSpecFile[]>('list_agent_specs', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  return structuredClone(getBrowserWorkspace(workspaceRoot).agent_specs);
}

export async function saveAgentSpec(
  relativePath: string,
  content: string,
  workspaceRoot?: string,
): Promise<AgentSpecFile> {
  if (isTauriRuntime()) {
    return invoke<AgentSpecFile>('save_agent_spec', {
      relativePath,
      content,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  const existing = record.agent_specs.find((s) => s.relative_path === relativePath);
  if (existing) {
    existing.content = content;
    return structuredClone(existing);
  }
  const name = relativePath.split('/').pop() ?? relativePath;
  const created: AgentSpecFile = { name, relative_path: relativePath, content };
  record.agent_specs.push(created);
  return structuredClone(created);
}

export async function listWorkspaceFiles(
  workspaceRoot?: string,
): Promise<WorkspaceFileEntry[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileEntry[]>('list_workspace_files', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  return Object.values(record.files).map((f) => ({
    relative_path: f.relative_path,
    name: f.relative_path.split('/').pop() ?? f.relative_path,
    language: f.language,
    size_bytes: f.content.length,
  }));
}

export async function readWorkspaceFile(
  relativePath: string,
  workspaceRoot?: string,
): Promise<WorkspaceFileContent> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileContent>('read_workspace_file', {
      relativePath,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewFail('read_file');
  const record = getBrowserWorkspace(workspaceRoot);
  const file = record.files[relativePath];
  if (!file) {
    // Browser preview: the prompt and role files are plain files of the project too.
    if (previewPromptFiles[relativePath] !== undefined) {
      return { relative_path: relativePath, language: 'markdown', content: previewPromptFiles[relativePath] };
    }
    if (relativePath === '.prism/prompts/README.md') {
      return { relative_path: relativePath, language: 'markdown', content: PREVIEW_PROMPT_README };
    }
    throw new Error(`File not found: ${relativePath}`);
  }
  return structuredClone(file);
}

/**
 * A picture of the project as a `data:` URL, read by a size-capped backend command (the path must stay inside
 * the project, only PNG, JPEG, GIF and WebP files, 5 MiB at most). The browser preview serves pictures a test
 * seeds with `window.__PRISM_PREVIEW_SEED_IMAGES = { 'docs/pic.png': 'data:image/png;base64,...' }`, under
 * the same path and type rules.
 */
export async function readWorkspaceImage(
  relativePath: string,
  workspaceRoot?: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>('read_workspace_image', {
      relativePath,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const w = window as unknown as { __PRISM_PREVIEW_SEED_IMAGES?: Record<string, string>; __prismImageReads?: string[] };
  (w.__prismImageReads = w.__prismImageReads ?? []).push(relativePath);
  const unsafe = relativePath.startsWith('/') || relativePath.split(/[\\/]/).includes('..');
  if (unsafe) throw new Error(`unsafe path rejected: ${relativePath}`);
  if (!/\.(png|jpe?g|gif|webp)$/i.test(relativePath)) throw new Error(`not a picture the editor can show: ${relativePath}`);
  const url = w.__PRISM_PREVIEW_SEED_IMAGES?.[relativePath];
  if (!url) throw new Error(`file not found: ${relativePath}`);
  return url;
}

export async function writeWorkspaceFile(
  relativePath: string,
  content: string,
  workspaceRoot?: string,
): Promise<WorkspaceFileContent> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileContent>('write_workspace_file', {
      relativePath,
      content,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewFail('write_file');
  const record = getBrowserWorkspace(workspaceRoot);
  const existing = record.files[relativePath];
  const updated: WorkspaceFileContent = {
    relative_path: relativePath,
    language: existing?.language ?? 'plaintext',
    content,
  };
  record.files[relativePath] = updated;
  return structuredClone(updated);
}

export async function getGitStatusAndDiff(
  workspaceRoot?: string,
): Promise<GitDiffReport> {
  if (isTauriRuntime()) {
    return invoke<GitDiffReport>('get_git_status_and_diff', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  return structuredClone(getBrowserWorkspace(workspaceRoot).git_report);
}

export async function overrideTicketModel(
  ticketId: string,
  model: string,
  rationale?: string,
  workspaceRoot?: string,
): Promise<WorkspaceSnapshot> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSnapshot>('override_ticket_model', {
      ticketId,
      model,
      rationale: rationale ?? null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }

  const record = getBrowserWorkspace(workspaceRoot);
  const modelsCfg = record.config.models ?? createDefaultModelsConfig();
  const catalog = buildBrowserModelCatalog(record);
  const resolved = resolveModelAlias(modelsCfg, model);
  if (!resolved) {
    throw new Error('model name must not be empty');
  }
  if (!catalog.effective_models.includes(resolved)) {
    throw new Error(
      `model override rejected: '${model}' (resolved: '${resolved}') is disallowed or unavailable in effective pool`,
    );
  }
  const target = record.dag.tickets.find((t) => t.id === ticketId);
  if (!target) {
    throw new Error(`Unknown ticket '${ticketId}'`);
  }
  target.model_assignment = {
    ...target.model_assignment,
    model: resolved,
    user_override: true,
    rationale:
      rationale && rationale.trim().length > 0
        ? rationale.trim()
        : `Manually overridden to ${resolved} in PRISM Inspector.`,
  };
  return buildBrowserSnapshot(record);
}

export async function listAvailableModels(
  refresh = false,
  workspaceRoot?: string,
  harnessOverride?: string,
  /** Only what is already known (the cache or the configured models): never probes. */
  cacheOnly = false,
): Promise<ModelCatalog> {
  if (isTauriRuntime()) {
    return invoke<ModelCatalog>('list_available_models', {
      refresh,
      harnessOverride: harnessOverride ?? null,
      workspaceRoot: workspaceRoot ?? null,
      cacheOnly,
    });
  }
  previewFail('list_models');
  if (refresh) await previewDelay();
  if (workspaceRoot && previewFolderProblem(workspaceRoot)) {
    const models = [STARTER_PLANNING_MODEL, STARTER_EXECUTION_MODEL];
    return {
      harness: STARTER_HARNESS,
      discovered_models: models,
      effective_models: models,
      aliases: {},
      allowed: [],
      denied: [],
      endpoints: [],
      verified: false,
      from_cache: false,
      updated_at_epoch_secs: Math.floor(Date.now() / 1000),
      warnings: [],
    };
  }
  const record = getBrowserWorkspace(workspaceRoot);
  const activeHarness = harnessOverride?.trim() || record.config.harness.active;
  if (refresh) {
    // Claude only, like a machine that has only Claude Code installed.
    const harnessSpecific =
      activeHarness === 'claude'
        ? ['haiku', 'sonnet', 'opus', ...CLAUDE_PREVIEW_MODEL_IDS]
        : [...CLAUDE_PREVIEW_MODEL_IDS];
    const discovered = [
      ...new Set([...configuredFallbackModels(record.config), ...harnessSpecific]),
    ].sort();
    record.model_cache = {
      discovered_models: discovered,
      verified: true,
      from_cache: false,
      updated_at_epoch_secs: Math.floor(Date.now() / 1000),
      warnings: [],
    };
  }
  const catalog = buildBrowserModelCatalog(record);
  return { ...catalog, harness: activeHarness };
}

export async function checkModelEndpoint(
  model: string,
  workspaceRoot?: string,
): Promise<ModelCheckReport> {
  if (isTauriRuntime()) {
    return invoke<ModelCheckReport>('check_model_endpoint', {
      model,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  // Tests: `window.__PRISM_PREVIEW_ENDPOINT_ERROR = 'text'` makes the check fail with that text.
  const failure = (window as unknown as { __PRISM_PREVIEW_ENDPOINT_ERROR?: string }).__PRISM_PREVIEW_ENDPOINT_ERROR;
  if (failure) throw new Error(failure);
  const record = getBrowserWorkspace(workspaceRoot);
  const modelsCfg = record.config.models ?? createDefaultModelsConfig();
  const catalog = buildBrowserModelCatalog(record);
  const requested = model.trim();
  const resolved = resolveModelAlias(modelsCfg, requested);
  const allowedByPolicy = catalog.effective_models.includes(resolved);
  const endpointEntry = Object.entries(modelsCfg.endpoints).find(
    ([key, ep]) => key === resolved || key === requested || ep.model === resolved,
  );

  if (endpointEntry) {
    const [epName, ep] = endpointEntry;
    return {
      requested,
      resolved_model: resolved,
      allowed_by_policy: allowedByPolicy,
      is_endpoint: true,
      endpoint_name: epName,
      base_url: ep.base_url,
      models_probe_ok: allowedByPolicy,
      chat_probe_ok: allowedByPolicy,
      latency_ms: 42,
      ok: allowedByPolicy,
      verified: allowedByPolicy,
      message: allowedByPolicy
        ? `/v1/models OK; /v1/chat/completions liveness OK (enable_thinking: false)`
        : `model '${resolved}' is disallowed by [models] policy`,
    };
  }

  return {
    requested,
    resolved_model: resolved,
    allowed_by_policy: allowedByPolicy,
    is_endpoint: false,
    endpoint_name: null,
    base_url: null,
    models_probe_ok: null,
    chat_probe_ok: null,
    latency_ms: null,
    ok: allowedByPolicy,
    verified: catalog.verified && allowedByPolicy,
    message: allowedByPolicy
      ? `model '${resolved}' is available on harness '${catalog.harness}'`
      : `model '${resolved}' is unavailable or disallowed by [models] policy`,
  };
}

export async function queueTicketFeedback(
  ticketId: string,
  message: string,
  source = 'planning_chat',
  workspaceRoot?: string,
): Promise<QueuedFeedbackItem[]> {
  if (isTauriRuntime()) {
    return invoke<QueuedFeedbackItem[]>('queue_ticket_feedback', {
      ticketId,
      message,
      source,
      workspaceRoot: workspaceRoot ?? null,
    });
  }

  const record = getBrowserWorkspace(workspaceRoot);
  const trimmed = message.trim();
  if (!trimmed) {
    throw new Error('Feedback message must not be empty');
  }
  const next: QueuedFeedbackItem = {
    id: `fb-${record.feedback_queue.length + 1}`,
    ticket_id: ticketId,
    message: trimmed,
    source,
    status: 'queued',
  };
  record.feedback_queue = [...record.feedback_queue, next];
  return structuredClone(record.feedback_queue);
}

export async function setLaunchMode(
  mode: LaunchMode,
  workspaceRoot?: string,
): Promise<LaunchMode> {
  if (isTauriRuntime()) {
    return invoke<LaunchMode>('set_launch_mode', {
      mode,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  record.launch_mode = mode;
  return record.launch_mode;
}

export async function updateStandupReviewConfig(
  standupReview: StandupReviewConfig,
  workspaceRoot?: string,
): Promise<WorkspaceSnapshot> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSnapshot>('update_standup_review_config', {
      standupReview,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  record.config.standup_review = {
    enabled: Boolean(standupReview.enabled),
    tts_engine: standupReview.tts_engine.trim() || 'kokoro',
    tts_voice: standupReview.tts_voice.trim() || 'af_heart',
    output_dir: standupReview.output_dir.trim() || '.prism/reviews',
    require_all_milestone_slices: Boolean(
      standupReview.require_all_milestone_slices,
    ),
  };
  return buildBrowserSnapshot(record);
}

export interface ReviewGenerationReport {
  milestone_id: string;
  version: string;
  video_path: string;
  review_manifest_path: string;
  covered_tickets: string[];
  narration_tracks: Array<{
    ticket_id: string;
    audio_path: string;
    engine: string;
    voice: string;
  }>;
}

export async function generateStandupReview(
  milestoneId: string,
  manifestPath?: string,
  workspaceRoot?: string,
): Promise<ReviewGenerationReport> {
  if (isTauriRuntime()) {
    return invoke<ReviewGenerationReport>('generate_standup_review', {
      milestoneId,
      manifestPath: manifestPath ?? null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  throw new Error('Stand-up review generation requires the compiled prism-desktop Tauri backend.');
}

export async function launchWorkspaceApp(
  mode: LaunchMode,
  workspaceRoot?: string,
): Promise<LaunchResult> {
  if (isTauriRuntime()) {
    return invoke<LaunchResult>('launch_workspace_app', {
      mode,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  record.launch_mode = mode;
  const stableTag =
    record.git_report.stable_tags[0] ??
    [...record.dag.milestones]
      .reverse()
      .find((m) => m.vision_e2e_passed && m.stable_git_tag)?.stable_git_tag ??
    'prism-stable-v0.1.0';
  const gitRef = mode === 'stable' ? stableTag : `HEAD (${record.git_report.branch})`;
  const checkoutPath =
    mode === 'stable'
      ? `${record.workspace_root}/.prism/worktrees/launch-stable-${stableTag.replace(/[^a-z0-9]/gi, '-').toLowerCase()}`
      : record.workspace_root;
  const commandLine =
    mode === 'stable'
      ? `sh -c 'echo "PRISM Stable Launch: ref=${gitRef}"'`
      : `sh -c 'echo "PRISM Experimental Launch: ref=${gitRef}"'`;
  const stdout =
    mode === 'stable'
      ? `PRISM Stable Launch: ref=${gitRef} cwd=${checkoutPath}`
      : `PRISM Experimental Launch: ref=${gitRef} cwd=${checkoutPath}`;

  const now = Math.floor(Date.now() / 1000);
  record.run_state.events = [
    ...record.run_state.events,
    {
      timestamp_epoch_secs: now,
      ticket_id: null,
      milestone_id: null,
      event_type: 'info',
      state: null,
      model: null,
      command: commandLine,
      exit_code: 0,
      tokens: null,
      message: `Launched ${mode === 'stable' ? 'Stable' : 'Experimental'} (${gitRef}) — exit 0`,
    },
  ];
  record.run_state.updated_at_epoch_secs = now;

  return {
    mode,
    git_ref: gitRef,
    checkout_path: checkoutPath,
    command_line: commandLine,
    exit_code: 0,
    ok: true,
    stdout,
    stderr: '',
    message: `Launched ${mode === 'stable' ? 'Stable' : 'Experimental'} (${gitRef}) via \`${commandLine}\` — exit 0`,
  };
}

export async function getRunState(workspaceRoot?: string): Promise<RunState> {
  if (isTauriRuntime()) {
    return invoke<RunState>('get_run_state', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (previewReadsFail()) throw new Error('The project folder cannot be read.');
  const record = getBrowserWorkspace(workspaceRoot);
  return structuredClone(record.run_state);
}

export async function startExecutionRun(
  maxParallel = 2,
  workspaceRoot?: string,
): Promise<StartRunResult> {
  if (isTauriRuntime()) {
    return invoke<StartRunResult>('start_execution_run', {
      maxParallel,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewFail('start_run');
  await previewDelay();
  const record = getBrowserWorkspace(workspaceRoot);
  const now = Math.floor(Date.now() / 1000);
  record.run_state.status = 'running';
  record.run_state.pause_requested = false;
  record.run_state.stopped = false;
  record.run_state.max_parallel = Math.max(1, maxParallel);
  record.run_state.updated_at_epoch_secs = now;

  // Deterministically advance the first ready ticket one step in browser preview mode
  const readyIds = computeReadyTicketIds(record.dag);
  const targetId = readyIds[0];
  if (targetId) {
    const ticket = record.dag.tickets.find((t) => t.id === targetId);
    if (ticket) {
      const fromState = ticket.implementation_state;
      const nextState =
        fromState === 'make_it_red'
          ? 'make_it_green'
          : fromState === 'make_it_green'
            ? 'perform_qa'
            : fromState;
      ticket.status = nextState === 'perform_qa' ? 'in_qa' : 'in_progress';
      ticket.implementation_state = nextState;
      ticket.model_assignment.context_tokens += 2400;

      const resolvedModel = resolveModelAlias(
        record.config.models,
        ticket.model_assignment.model,
      );
      record.run_state.tickets[ticket.id] = {
        ...(record.run_state.tickets[ticket.id] ?? {
          ticket_id: ticket.id,
          status: ticket.status,
          resolved_model: resolvedModel,
          worktree_branch: ticket.worktree_branch,
          worktree_path: `.prism/worktrees/${ticket.id.toLowerCase()}`,
          context_tokens: ticket.model_assignment.context_tokens,
          attempts: 0,
          escalation: null,
        }),
        status: ticket.status,
        resolved_model: resolvedModel,
        context_tokens: ticket.model_assignment.context_tokens,
        attempts: (record.run_state.tickets[ticket.id]?.attempts ?? 0) + 1,
      };
      record.run_state.events = [
        ...record.run_state.events,
        {
          timestamp_epoch_secs: now,
          ticket_id: ticket.id,
          milestone_id: ticket.milestone_id,
          event_type: 'state_transition',
          state: nextState,
          model: resolvedModel,
          command: null,
          exit_code: null,
          tokens: ticket.model_assignment.context_tokens,
          message: `${fromState} -> ${nextState}: Slice ${ticket.id} advanced in isolated worktree (${record.run_state.domain_profile}).`,
        },
        {
          timestamp_epoch_secs: now,
          ticket_id: ticket.id,
          milestone_id: ticket.milestone_id,
          event_type: 'command_exit',
          state: nextState,
          model: resolvedModel,
          command: 'cargo test',
          exit_code: 0,
          tokens: ticket.model_assignment.context_tokens,
          message: 'required_command `cargo test` passed (exit 0)',
        },
      ];
    }
  } else {
    record.run_state.events = [
      ...record.run_state.events,
      {
        timestamp_epoch_secs: now,
        ticket_id: null,
        milestone_id: null,
        event_type: 'info',
        state: null,
        model: null,
        command: null,
        exit_code: null,
        tokens: null,
        message: `Execution run active (max_parallel=${record.run_state.max_parallel}).`,
      },
    ];
  }

  return {
    started: true,
    already_running: false,
    active_pid: null,
    message: 'Run started.',
    state: structuredClone(record.run_state),
  };
}

/** Phase, process and agents working of the workspace's run, whoever started it. */
export async function getRunControlStatus(workspaceRoot?: string): Promise<RunControlStatus> {
  if (isTauriRuntime()) {
    return invoke<RunControlStatus>('get_run_control_status', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  const run = record.run_state;
  const working: ActiveStep[] = [];
  if (run.status === 'running') {
    for (const t of record.dag.tickets) {
      if (t.status === 'in_progress' || t.status === 'in_qa') {
        working.push({
          ticket_id: t.id,
          state_id: t.implementation_state,
          agent: 'preview',
          since_epoch_secs: run.updated_at_epoch_secs,
        });
      }
    }
  }
  const phase: RunPhase =
    run.status === 'running'
      ? run.pause_requested
        ? 'pausing'
        : 'running'
      : run.status === 'completed'
        ? 'completed'
        : run.status === 'blocked'
          ? 'blocked'
          : run.stopped
            ? 'stopped'
            : run.status === 'paused'
              ? 'paused'
              : 'not_started';
  return {
    phase,
    pid: run.status === 'running' ? 1 : null,
    pause_pending: phase === 'pausing',
    working,
    awaiting_human: [],
    awaiting_approval: [],
    blocked: [],
    waiting_for_usage: [],
    waiting_for_base: [],
    acceptance: run.acceptance
      ? {
          round: run.acceptance.round,
          phase: run.acceptance.phase,
          percent: run.acceptance.percent ?? null,
          critical: (run.acceptance.issues ?? []).filter((i) => i.severity === 'critical').length,
          major: (run.acceptance.issues ?? []).filter((i) => i.severity === 'major').length,
          minor: (run.acceptance.issues ?? []).filter((i) => i.severity === 'minor').length,
          outcome: run.acceptance.outcome ?? null,
        }
      : null,
  };
}

/** Stop the active run now: agents are killed, the steps in flight are requeued. */
export async function stopExecutionRun(workspaceRoot?: string): Promise<StopRunResult> {
  if (isTauriRuntime()) {
    return invoke<StopRunResult>('stop_execution_run', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewFail('stop_run');
  const record = getBrowserWorkspace(workspaceRoot);
  const interrupted: ActiveStep[] = record.dag.tickets
    .filter((t) => t.status === 'in_progress' || t.status === 'in_qa')
    .map((t) => ({
      ticket_id: t.id,
      state_id: t.implementation_state,
      agent: 'preview',
      since_epoch_secs: record.run_state.updated_at_epoch_secs,
    }));
  record.run_state.status = 'paused';
  record.run_state.stopped = true;
  record.run_state.pause_requested = false;
  record.run_state.updated_at_epoch_secs = Math.floor(Date.now() / 1000);
  return {
    stopped: true,
    interrupted,
    message:
      interrupted.length === 0
        ? 'The run was stopped. No agent step was in flight.'
        : `The run was stopped. Interrupted: ${interrupted.map((i) => i.ticket_id).join(', ')}. Each is redone when you resume.`,
    state: structuredClone(record.run_state),
  };
}

export async function pauseExecutionRun(workspaceRoot?: string): Promise<ControlResult> {
  if (isTauriRuntime()) {
    return invoke<ControlResult>('pause_execution_run', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewFail('pause_run');
  await previewDelay();
  const record = getBrowserWorkspace(workspaceRoot);
  const now = Math.floor(Date.now() / 1000);
  record.run_state.pause_requested = true;
  record.run_state.status = 'paused';
  record.run_state.updated_at_epoch_secs = now;
  record.run_state.events = [
    ...record.run_state.events,
    {
      timestamp_epoch_secs: now,
      ticket_id: null,
      milestone_id: null,
      event_type: 'info',
      state: null,
      model: null,
      command: null,
      exit_code: null,
      tokens: null,
      message: 'Pause requested by user; active wave halted cleanly.',
    },
  ];
  return browserControlResult(record, 'Paused.');
}

/** Browser preview: changes apply at once, there is never a separate run process. */
/** Browser preview, for tests: `window.__PRISM_PREVIEW_QUEUE_CONTROLS = true` answers like a running build: queued, not applied. */
function browserControlResult(record: BrowserWorkspaceRecord, message: string): ControlResult {
  const queued = (window as unknown as { __PRISM_PREVIEW_QUEUE_CONTROLS?: boolean }).__PRISM_PREVIEW_QUEUE_CONTROLS === true;
  return {
    applied: !queued,
    run_active: queued,
    message: queued ? 'Asked the planner to unblock it. The build applies this at its next safe point.' : message,
    state: structuredClone(record.run_state),
  };
}

function emptyUsage() {
  return {
    input_tokens: 0,
    output_tokens: 0,
    cache_creation_input_tokens: 0,
    cache_read_input_tokens: 0,
    cost_micro_usd: 0,
    dispatches: 0,
    estimated: false,
    turns: 0,
  };
}

const DESKTOP_ONLY = 'This needs the PRISM desktop app; the browser preview has no workspace to change.';

/** Board entries, token usage and whether a run is active (desktop app only). */
export async function getWorkspaceActivity(workspaceRoot?: string): Promise<WorkspaceActivity> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceActivity>('get_workspace_activity', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (previewReadsFail()) throw new Error('The project folder cannot be read.');
  if (previewHas('phase4') || previewMarkdownOn()) {
    const now = Math.floor(Date.now() / 1000);
    const long =
      'The export step now writes the annotations in one pass and keeps the page order stable; the three end-to-end tests cover an empty document, a document with one page and a document with two hundred pages. '.repeat(
        4,
      );
    const board: WorkspaceActivity['board'] = previewHas('phase5') || previewMarkdownOn()
      ? [
          ...['attempt', 'review', 'gate', 'handoff'].map((kind, idx) => ({
            id: `preview-${idx}`,
            timestamp_epoch_secs: now - 60 * (5 - idx),
            subject: 'T04',
            kind: kind as WorkspaceActivity['board'][number]['kind'],
            author_role: idx % 2 === 0 ? 'implement' : 'qa',
            author_model: 'claude-haiku-5-5',
            state_id: 'make_it_green',
            body: previewMarkdownOn() ? FIXTURE_PLACE : long,
            // The first entry carries every fact an entry can have; the second was sent back.
            metadata:
              idx === 0
                ? {
                    changed_files: ['src/export.rs', 'tests/export.rs'],
                    command: 'cargo test --workspace',
                    exit_code: 0,
                    output_tail: 'test result: ok. 14 passed; 0 failed',
                  }
                : idx === 1
                  ? { outcome: 'changes_requested' }
                  : {},
            usage: idx < 2 ? { ...emptyUsage(), dispatches: 1, input_tokens: 18000, output_tokens: 2200, cost_micro_usd: 70000 } : null,
          })),
          ...(new URLSearchParams(window.location.search).get('override') === '1' ? [
          {
            // A choice the planner made for you, with the other options to switch to.
            id: 'preview-5',
            timestamp_epoch_secs: now - 45,
            subject: 'T05',
            kind: 'decision' as const,
            author_role: 'planner',
            author_model: 'claude-opus-5-5',
            state_id: null,
            body: 'Chose SQLite for the notes.',
            metadata: { outcome: 'decision_auto', decision_id: 'D1', options: ['Use SQLite', 'Use plain files'] },
            usage: null,
          }
          ] : []),
          {
            id: 'preview-4',
            timestamp_epoch_secs: now - 30,
            subject: 'T05',
            kind: 'comment' as const,
            author_role: 'human',
            author_model: null,
            state_id: null,
            body: 'Keep the export under two seconds.',
            metadata: {},
            usage: null,
          },
        ]
      : [];
    // Cost per input token differs by tool, so a share of cost is not a share of tokens.
    const used = (dispatches: number, input: number, microPerToken = 10) => ({
      ...emptyUsage(),
      dispatches,
      input_tokens: input,
      output_tokens: Math.round(input / 10),
      cost_micro_usd: input * microPerToken,
    });
    return {
      active_run_pid: null,
      board,
      usage_by_model: {
        'claude-haiku-5-5': used(6, 60000),
        'claude-agent/claude-haiku-5-5': used(2, 20000, 5),
      },
      usage_by_role: { implement: used(5, 50000), qa: used(3, 30000) },
      usage_by_harness: { claude: used(6, 60000), opencode: used(2, 20000, 5) },
      usage_on_fallback: used(2, 20000, 5),
      fresh: used(8, 80000),
      resumed: emptyUsage(),
      by_ticket: {},
      pending_requests: 0,
    };
  }
  return {
    active_run_pid: null,
    starting: previewScenario() === 'starting' ? true : undefined,
    board: previewReplaced()
      ? [
          {
            id: 'preview-replaced',
            timestamp_epoch_secs: Math.floor(Date.now() / 1000) - 120,
            subject: 'T09',
            kind: 'plan_change' as const,
            author_role: 'planner',
            author_model: null,
            state_id: null,
            body: 'Split into two smaller tickets.',
            metadata: { replacements: ['T08', 'T10'] },
            usage: null,
          },
          {
            id: 'preview-rejected',
            timestamp_epoch_secs: Math.floor(Date.now() / 1000) - 60,
            subject: 'T08',
            kind: 'attempt' as const,
            author_role: 'orchestrator',
            author_model: null,
            state_id: null,
            body: 'Rejected assignment: the build is running.',
            metadata: { outcome: 'rejected' },
            usage: null,
          },
        ]
      : [],
    usage_by_model: {},
    usage_by_role: {},
    fresh: emptyUsage(),
    resumed: emptyUsage(),
    by_ticket: {},
    pending_requests: 0,
  };
}

/** Post a comment as the human to a ticket, `milestone:<id>` or `general`. */
export async function postBoardComment(
  subject: string,
  body: string,
  workspaceRoot?: string,
): Promise<ControlResult> {
  if (isTauriRuntime()) {
    return invoke<ControlResult>('post_board_comment', {
      subject,
      body,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  throw new Error(DESKTOP_ONLY);
}

/** Override a decision PRISM took itself: an option number or the person's own text. */
export async function overrideDecision(
  decisionId: string,
  choice: string,
  workspaceRoot?: string,
): Promise<ControlResult> {
  if (isTauriRuntime()) {
    return invoke<ControlResult>('override_decision', {
      decisionId,
      choice,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  throw new Error(DESKTOP_ONLY);
}

/** Assign a ticket to a model, or to the human when `model` is null. */
export async function assignTicket(
  ticketId: string,
  model: string | null,
  workspaceRoot?: string,
): Promise<ControlResult> {
  if (isTauriRuntime()) {
    return invoke<ControlResult>('assign_ticket', {
      ticketId,
      model,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewFail('assign_ticket');
  if (previewCanAssign()) {
    const record = getBrowserWorkspace(workspaceRoot);
    const ticket = record.dag.tickets.find((t) => t.id === ticketId);
    if (!ticket) throw new Error(`No ticket ${ticketId}`);
    if (model === null) ticket.assignee = 'human';
    else {
      ticket.assignee = 'model';
      ticket.model_assignment = { ...ticket.model_assignment, model, user_override: true };
    }
    return browserControlResult(record, 'Assigned.');
  }
  throw new Error(DESKTOP_ONLY);
}

/** Hand in the human's work on a human-assigned ticket. */
export async function submitTicket(
  ticketId: string,
  summary: string,
  workspaceRoot?: string,
): Promise<ControlResult> {
  if (isTauriRuntime()) {
    return invoke<ControlResult>('submit_ticket', {
      ticketId,
      summary,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  throw new Error(DESKTOP_ONLY);
}

/** Approve or reject a ticket parked at a human gate. A rejection needs a note. */
export async function decideTicketGate(
  ticketId: string,
  approved: boolean,
  note: string,
  workspaceRoot?: string,
): Promise<ControlResult> {
  if (isTauriRuntime()) {
    return invoke<ControlResult>('decide_ticket_gate', {
      ticketId,
      approved,
      note,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  // Browser preview: record the decision on the sample data so the screen can be tried.
  const record = getBrowserWorkspace(workspaceRoot);
  const ts = record.run_state.tickets[ticketId];
  const ticket = record.dag.tickets.find((t) => t.id === ticketId);
  if (!ts || !ticket || !ts.awaiting_approval) {
    throw new Error(`${ticketId} is not waiting for approval.`);
  }
  ts.awaiting_approval = null;
  ts.status = 'in_progress';
  ticket.status = 'in_progress';
  return browserControlResult(
    record,
    `${ticketId} is ${approved ? 'approved' : 'rejected'}. Start the run to continue.`,
  );
}

/** Release a milestone that waits for a human; its end-to-end check runs again. */
export async function resolveMilestone(
  milestoneId: string,
  resolutionNote: string,
  workspaceRoot?: string,
): Promise<ControlResult> {
  if (isTauriRuntime()) {
    return invoke<ControlResult>('resolve_milestone', {
      milestoneId,
      resolutionNote,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  // Browser preview: the failed check is released.
  const record = getBrowserWorkspace(workspaceRoot);
  if (record.run_state.needs_human) delete record.run_state.needs_human[`milestone:${milestoneId}`];
  return browserControlResult(record, `Milestone ${milestoneId} will be checked again.`);
}

/** Subscribe to plan-generation progress; returns the unsubscribe function. */
export async function onPlanProgress(
  handler: (event: PlanProgressEvent) => void,
): Promise<() => void> {
  if (isTauriRuntime()) {
    return listen<PlanProgressEvent>('plan-progress', (event) => handler(event.payload));
  }
  previewIncrement.listeners.add(handler);
  return () => {
    previewIncrement.listeners.delete(handler);
  };
}

/** Browser preview: the commands a project's plan and config would allow, with their sources. */
const PREVIEW_PROJECT_COMMANDS: EffectivePermissions['entries'] = [
  { command: 'npm ci', source: 'project', origin: 'setup command' },
  { command: 'cargo test', source: 'project', origin: 'required command of state perform_qa' },
  { command: 'cargo fmt', source: 'project', origin: 'required command of state perform_qa' },
  { command: 'npm run test:e2e', source: 'project', origin: 'merge gate command' },
  { command: 'git status', source: 'git', origin: 'git (read-only)' },
  { command: 'git diff', source: 'git', origin: 'git (read-only)' },
  { command: 'cargo build', source: 'toolchain', origin: 'cargo (Rust toolchain)' },
];
const previewPermissionModes = new Map<string, PermissionMode>();
const previewUserCommands = new Map<string, string[]>();

function previewEffectivePermissions(workspaceRoot?: string): EffectivePermissions {
  const key = workspaceRoot ?? activeBrowserWorkspaceRoot ?? '';
  const mode = previewPermissionModes.get(key) ?? 'project_commands';
  if (mode === 'allow_everything') return { mode, reviewers: 'allow_everything', entries: [] };
  const user = (previewUserCommands.get(key) ?? []).map((command) => ({
    command,
    source: 'user' as const,
    origin: 'added by you',
  }));
  return { mode, reviewers: 'allow_everything', entries: [...PREVIEW_PROJECT_COMMANDS, ...user] };
}

/** What agents may run in a workspace: the mode and the allowed commands with their sources. */
export async function getEffectivePermissions(
  workspaceRoot?: string,
): Promise<EffectivePermissions> {
  if (isTauriRuntime()) {
    return invoke<EffectivePermissions>('get_effective_permissions', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  return previewEffectivePermissions(workspaceRoot);
}

/** One click on a refused command's card: allow it (and release the tickets waiting on it). */
export async function allowAgentCommand(
  command: string,
  workspaceRoot?: string,
): Promise<EffectivePermissions> {
  if (isTauriRuntime()) {
    return invoke<EffectivePermissions>('allow_agent_command', {
      command,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  await previewDelay();
  const key = workspaceRoot ?? activeBrowserWorkspaceRoot ?? '';
  previewUserCommands.set(key, [...(previewUserCommands.get(key) ?? []), command.trim()]);
  const record = getBrowserWorkspace(workspaceRoot);
  for (const [name, request] of Object.entries(record.run_state.human_requests ?? {})) {
    if (request.kind === 'permission' && request.command === command) {
      delete record.run_state.human_requests![name];
    }
  }
  return previewEffectivePermissions(workspaceRoot);
}

/** Switch the permission mode (`allow_everything` releases every refused-command card). */
export async function setAgentPermissionMode(
  mode: PermissionMode,
  workspaceRoot?: string,
): Promise<EffectivePermissions> {
  if (isTauriRuntime()) {
    return invoke<EffectivePermissions>('set_agent_permission_mode', {
      mode,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const key = workspaceRoot ?? activeBrowserWorkspaceRoot ?? '';
  previewPermissionModes.set(key, mode);
  if (mode === 'allow_everything') {
    const record = getBrowserWorkspace(workspaceRoot);
    for (const [name, request] of Object.entries(record.run_state.human_requests ?? {})) {
      if (request.kind === 'permission') delete record.run_state.human_requests![name];
    }
  }
  return previewEffectivePermissions(workspaceRoot);
}

/** The wizard's review line: how many project commands the plan's agents may run. */
export async function previewAgentPermissions(
  dag: TicketDag,
  qaRequiredCommands: string[] | null | undefined,
  runWithoutAsking: boolean,
  harness?: string,
  testStrategy?: string,
): Promise<PermissionPreview> {
  if (isTauriRuntime()) {
    return invoke<PermissionPreview>('preview_agent_permissions', {
      dag,
      qaRequiredCommands: qaRequiredCommands ?? null,
      runWithoutAsking,
      harness: harness ?? null,
      testStrategy: testStrategy ?? null,
    });
  }
  const gate = (qaRequiredCommands ?? []).length;
  return {
    mode: runWithoutAsking ? 'allow_everything' : 'project_commands',
    // The gate commands, the plan's setup commands and the always-on git reads and toolchain.
    project_commands: gate + (dag.setup_commands?.length ?? 0) + 9 + 6,
  };
}

export async function resolveEscalation(
  ticketId: string,
  resolutionNote: string,
  resumeState?: string,
  workspaceRoot?: string,
): Promise<ControlResult> {
  if (isTauriRuntime()) {
    return invoke<ControlResult>('resolve_escalation', {
      ticketId,
      resolutionNote,
      resumeState: resumeState ?? null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewFail('resolve_escalation');
  if (typeof window !== 'undefined') {
    (window as unknown as { __PRISM_LAST_RESOLVE?: unknown }).__PRISM_LAST_RESOLVE = { ticketId, note: resolutionNote };
  }
  const record = getBrowserWorkspace(workspaceRoot);
  const now = Math.floor(Date.now() / 1000);
  const note = resolutionNote.trim() || 'Approved by user in Inspector.';
  const ticket = record.dag.tickets.find((t) => t.id === ticketId);
  if (!ticket) {
    throw new Error(`Unknown ticket '${ticketId}'`);
  }
  ticket.status = 'queued';
  if (resumeState?.trim()) {
    ticket.implementation_state = resumeState.trim();
  }
  // The answer also releases the open request this ticket belongs to.
  if (record.run_state.needs_human) delete record.run_state.needs_human[ticketId];
  for (const [name, request] of Object.entries(record.run_state.human_requests ?? {})) {
    if (!request.tickets.includes(ticketId)) continue;
    delete record.run_state.human_requests![name];
    for (const id of request.tickets) {
      const other = record.dag.tickets.find((t) => t.id === id);
      if (other) other.status = 'queued';
      const state = record.run_state.tickets[id];
      if (state) {
        state.status = 'queued';
        state.awaiting_request = null;
      }
    }
  }
  const ts = record.run_state.tickets[ticketId];
  if (ts) {
    ts.status = 'queued';
    if (ts.escalation) {
      ts.escalation = {
        ...ts.escalation,
        resolved: true,
        resolution_note: note,
      };
    }
    ts.pending_resolution_note = note;
  }
  if (record.run_state.status === 'blocked') {
    record.run_state.status = 'paused';
  }
  record.run_state.updated_at_epoch_secs = now;
  record.run_state.events = [
    ...record.run_state.events,
    {
      timestamp_epoch_secs: now,
      ticket_id: ticketId,
      milestone_id: ticket.milestone_id,
      event_type: 'escalation',
      state: ticket.implementation_state,
      model: null,
      command: null,
      exit_code: null,
      tokens: ticket.model_assignment.context_tokens,
      message: `Escalation resolved for ${ticketId}: ${note}`,
    },
  ];
  return browserControlResult(record, `${ticketId} is unblocked and queued again.`);
}

export async function dispatchPlanningChat(
  prompt: string,
  ticketIds?: string[],
  contextKind?: string,
  workspaceRoot?: string,
  importDir?: string,
  importPaths?: string[],
  importScope?: string,
): Promise<PlanningChatResponse> {
  if (isTauriRuntime()) {
    return invoke<PlanningChatResponse>('dispatch_planning_chat', {
      importScope: importScope ?? null,
      prompt,
      ticketIds: ticketIds ?? null,
      contextKind: contextKind ?? null,
      workspaceRoot: workspaceRoot ?? null,
      importDir: importDir ?? null,
      importPaths: importPaths ?? null,
    });
  }
  previewFail('planning_chat');
  const record = getBrowserWorkspace(workspaceRoot);
  const modelsCfg = record.config.models ?? createDefaultModelsConfig();
  const planningModel =
    resolveModelAlias(modelsCfg, 'planning') ||
    resolveModelAlias(modelsCfg, record.config.planning.default_model);

  const queued = record.feedback_queue.filter(
    (item) =>
      item.status === 'queued' &&
      (!ticketIds || ticketIds.length === 0 || ticketIds.includes(item.ticket_id)),
  );
  const dispatchedIds = queued.map((q) => q.id);
  record.feedback_queue = record.feedback_queue.map((item) =>
    dispatchedIds.includes(item.id) ? { ...item, status: 'dispatched' } : item,
  );

  const summary = previewMarkdownOn()
    ? FIXTURE_PLACE
    : contextKind === 'setup_wizard'
      ? `Planning agent (${planningModel}) reviewed Setup Wizard scope under ${record.run_state.domain_profile}: thin tickets confirmed.`
      : `Dispatched ${dispatchedIds.length} queued feedback item(s) to ${planningModel} on ${record.config.harness.active}; plan updated.`;

  const now = Math.floor(Date.now() / 1000);
  record.run_state.events = [
    ...record.run_state.events,
    {
      timestamp_epoch_secs: now,
      ticket_id: ticketIds?.[0] ?? queued[0]?.ticket_id ?? null,
      milestone_id: null,
      event_type: 'info',
      state: 'planning_chat',
      model: planningModel,
      command: null,
      exit_code: 0,
      tokens: null,
      message: summary,
    },
  ];
  record.run_state.updated_at_epoch_secs = now;

  return {
    model: planningModel,
    harness: record.config.harness.active,
    summary,
    signal: { signal: 'advance', summary },
    raw_output: JSON.stringify({ signal: 'advance', summary }),
    dispatched_feedback_ids: dispatchedIds,
    updated_queue: structuredClone(record.feedback_queue),
  };
}

// ---------------------------------------------------------------------------------------------
// Prompt and agent files, prerequisites, window preferences
// ---------------------------------------------------------------------------------------------

/** Browser preview only: a few files so the Settings screen can be tried. */
const PREVIEW_PROMPT_DEFAULTS: Record<string, { group: string; purpose: string; text: string }> = {
  '.prism/prompts/slice/frame.md': {
    group: 'slice',
    purpose: 'Prompt of a fresh agent step',
    text: '# PRISM task\n- Ticket: {{ticket.id}} — {{ticket.title}}\n\n{"signal": "advance", "summary": "..."}\n',
  },
  '.prism/prompts/shared/rules.md': {
    group: 'shared',
    purpose: 'Process-safety rules in every prompt',
    text: '## Rules\n- Work only inside this directory.\n',
  },
  '.prism/agents/slice-planner.md': {
    group: 'agents',
    purpose: 'Planner guidance: tickets, layout, environment',
    text: '# Planner guidance\n- One ticket is ONE user-visible capability.\n',
  },
};
// The role files the preview project lists are prompt files too (the Prompts and Advanced editors open them).
for (const spec of defaultAgentSpecs()) {
  PREVIEW_PROMPT_DEFAULTS[spec.relative_path] ??= { group: 'agents', purpose: spec.name.replace(/\.md$/, ''), text: spec.content };
}
/** Browser preview: the documentation table the Prompts editor reads its placeholders from. */
const PREVIEW_PROMPT_README =
  '# PRISM prompt templates\n\n## Files and their placeholders\n\n| File | Used for | Placeholders |\n| --- | --- | --- |\n' +
  '| `slice/frame.md` | prompt of a fresh agent step | `ticket.id`, `ticket.title`, `state.id`, `criteria` (list) |\n' +
  '| `shared/rules.md` | included by the frames | `scratch` |\n';
const previewPromptFiles: Record<string, string> = Object.fromEntries(
  Object.entries(PREVIEW_PROMPT_DEFAULTS).map(([path, def]) => [path, def.text]),
);

// Tests change a prompt file the way the app's editor would: `window.__PRISM_PREVIEW_EDIT_PROMPT(path, text)`.
if (typeof window !== 'undefined') {
  (window as unknown as { __PRISM_PREVIEW_EDIT_PROMPT?: (path: string, text: string) => void }).__PRISM_PREVIEW_EDIT_PROMPT = (
    path,
    text,
  ) => {
    if (path in previewPromptFiles) previewPromptFiles[path] = text;
  };
  // ...and reads what the app saved: `window.__PRISM_PREVIEW_READ_PROMPT(path)`.
  (window as unknown as { __PRISM_PREVIEW_READ_PROMPT?: (path: string) => string | undefined }).__PRISM_PREVIEW_READ_PROMPT = (path) =>
    previewPromptFiles[path];
}

function previewDiff(before: string, after: string): string {
  if (before === after) return '';
  const a = before.split('\n');
  const b = after.split('\n');
  return [
    ...a.filter((line) => !b.includes(line)).map((line) => `- ${line}`),
    ...b.filter((line) => !a.includes(line)).map((line) => `+ ${line}`),
  ].join('\n');
}

function previewPromptContent(path: string): PromptFileContent {
  const def = PREVIEW_PROMPT_DEFAULTS[path];
  if (!def) throw new Error(`${path} is not a prompt or agent file.`);
  return {
    path,
    content: previewPromptFiles[path],
    default_content: def.text,
    diff: previewDiff(def.text, previewPromptFiles[path]),
  };
}

/** Every prompt and agent file with its status against the factory default. */
export async function listPromptFiles(workspaceRoot?: string): Promise<PromptFileStatus[]> {
  if (isTauriRuntime()) {
    return invoke<PromptFileStatus[]>('list_prompt_files', {
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  return Object.entries(PREVIEW_PROMPT_DEFAULTS).map(([path, def]) => ({
    path,
    group: def.group,
    purpose: def.purpose,
    status: previewPromptFiles[path] === def.text ? 'default' : 'modified',
    unknown_placeholders: [],
    signal_missing: false,
  }));
}

export async function readPromptFile(
  path: string,
  workspaceRoot?: string,
): Promise<PromptFileContent> {
  if (isTauriRuntime()) {
    return invoke<PromptFileContent>('read_prompt_file', {
      path,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  return previewPromptContent(path);
}

export async function savePromptFile(
  path: string,
  content: string,
  workspaceRoot?: string,
): Promise<PromptFileContent> {
  if (isTauriRuntime()) {
    return invoke<PromptFileContent>('save_prompt_file', {
      path,
      content,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (!content.trim()) {
    throw new Error('An empty file would be replaced by the factory default; restore it instead.');
  }
  previewPromptContent(path);
  previewPromptFiles[path] = content;
  return previewPromptContent(path);
}

/** Restore one file, or every file when `path` is null, to the factory default. */
export async function restorePromptFiles(
  path: string | null,
  workspaceRoot?: string,
): Promise<string[]> {
  if (isTauriRuntime()) {
    return invoke<string[]>('restore_prompt_files', {
      path,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const targets = path ? [path] : Object.keys(PREVIEW_PROMPT_DEFAULTS);
  const restored: string[] = [];
  for (const target of targets) {
    const def = PREVIEW_PROMPT_DEFAULTS[target];
    if (def && previewPromptFiles[target] !== def.text) {
      previewPromptFiles[target] = def.text;
      restored.push(target);
    }
  }
  return restored;
}

/** Check tools on this computer: the given ones (wizard) or the open project's (null). */
export async function checkPrerequisites(
  prerequisites: Prerequisite[] | null,
  workspaceRoot?: string,
): Promise<PrerequisiteStatus[]> {
  if (isTauriRuntime()) {
    return invoke<PrerequisiteStatus[]>('check_prerequisites', {
      prerequisites,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  // Browser preview: nothing can be checked; the second tool is shown as missing. The open
  // project's own list (null) names one missing tool when the folder name says so.
  if (prerequisites === null) {
    return /lacking-tools/.test(workspaceRoot ?? '')
      ? [
          { name: 'git', check: 'git --version', install_hint: '', present: true, detail: '' },
          {
            name: 'ffmpeg',
            check: 'ffmpeg -version',
            install_hint: 'Install ffmpeg from ffmpeg.org.',
            present: false,
            detail: '',
          },
        ]
      : [];
  }
  return (prerequisites ?? []).map((p, idx) => ({ ...p, present: idx !== 1, detail: '' }));
}

const DEFAULT_WINDOW_PREFS: WindowPrefs = {
  default_width: 1920,
  default_height: 1080,
  remember_geometry: true,
  reopen_maximized: false,
  skip_suggestions: false,
  attention_alerts: true,
  last: null,
};
let previewWindowPrefs: WindowPrefs = { ...DEFAULT_WINDOW_PREFS, skip_suggestions: previewSkipSuggestions() };

/** Browser preview: the "skip suggestions" choice outlives a reload, like the app's own file. */
function previewSkipSuggestions(): boolean {
  try {
    return window.localStorage.getItem('prism-preview-skip-suggestions') === '1';
  } catch {
    return false;
  }
}

export async function getWindowPrefs(): Promise<WindowPrefs> {
  if (isTauriRuntime()) return invoke<WindowPrefs>('get_window_prefs');
  return { ...previewWindowPrefs };
}

/**
 * Ask for attention outside the window: the taskbar entry flashes and a system notification
 * appears. The caller has already decided it is wanted (window not focused, switch on). In the
 * browser preview the calls are recorded on `window.__PRISM_PREVIEW_ALERTS` for tests.
 */
export async function attentionAlert(title: string, body: string, notify = true): Promise<void> {
  if (isTauriRuntime()) {
    await invoke('attention_alert', { title, body, notify });
    return;
  }
  const w = window as unknown as { __PRISM_PREVIEW_ALERTS?: { title: string; body: string }[] };
  (w.__PRISM_PREVIEW_ALERTS ??= []).push({ title, body });
}

export async function setWindowPrefs(prefs: WindowPrefs): Promise<WindowPrefs> {
  if (isTauriRuntime()) return invoke<WindowPrefs>('set_window_prefs', { prefs });
  previewWindowPrefs = {
    ...prefs,
    default_width: Math.max(1024, prefs.default_width),
    default_height: Math.max(640, prefs.default_height),
  };
  try {
    window.localStorage.setItem('prism-preview-skip-suggestions', prefs.skip_suggestions ? '1' : '0');
  } catch {
    // Private windows may refuse storage: the choice then lasts until the page closes.
  }
  return { ...previewWindowPrefs };
}

/**
 * Read a folder the person wants to import (nothing is written). Browser preview: a sample
 * dossier; a path containing `already-prism` is refused like a folder that has a `.prism`.
 */
export async function scanImportFolder(
  path: string,
  paths: string[] = [],
  scope?: string,
): Promise<ProjectDossier> {
  if (isTauriRuntime()) {
    return invoke<ProjectDossier>('scan_import_folder', { path, paths, scope: scope ?? null });
  }
  if (/already-prism/.test(path)) {
    throw new Error(
      `${path} is already a PRISM project (it has a .prism folder or a prism.config.toml). Open it instead.`,
    );
  }
  if (/uncommitted/.test(path)) {
    throw new Error(
      `${path} has uncommitted changes (M src/App.tsx). Commit or stash your changes first; PRISM won't touch uncommitted work.`,
    );
  }
  const name = path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || 'project';
  const real = /real-e2e/.test(path) ? 4 : 0;
  return {
    name,
    root: path,
    kind: 'app',
    stack: ['TypeScript', 'React', 'Vite'],
    languages: [
      { name: 'TypeScript', files: 120 },
      { name: 'CSS', files: 12 },
    ],
    manifests: [{ path: 'package.json', kind: 'package.json', summary: ['scripts: build, test, lint, test:e2e'] }],
    docs: [{ path: 'README.md', text: '# Notes\n', truncated: false }],
    commands: [
      { role: 'setup', command: 'npm ci', source: 'package.json' },
      { role: 'build', command: 'npm run build', source: 'package.json' },
      { role: 'lint', command: 'npm run lint', source: 'package.json' },
      { role: 'test', command: 'npm test', source: 'package.json' },
      { role: 'e2e', command: 'npm run test:e2e', source: 'package.json' },
    ],
    tests: {
      test_files: 24 + real,
      folders: ['src', 'e2e'],
      runners: ['Vitest', 'Playwright'],
      naming: ['*.test.ts', '*.e2e.ts'],
      e2e_globs: ['e2e/**'],
      e2e_total: 6 + real,
      e2e_real: real,
      e2e_stand_in: 6,
      stand_in_files: [],
    },
    conventions: {
      source_roots: ['src', 'e2e'],
      test_location: 'unit and integration tests: src; end-to-end specs: e2e',
      test_naming: '*.test.ts, *.e2e.ts',
    },
    tree: ['src/ (120 files)', 'e2e/ (6 files)', 'package.json'],
    recent_commits: ['feat: first notes'],
    skipped_sensitive: 1,
    needs_e2e_harness: real === 0,
    detection: previewDetection(path),
    ...previewScanReport(path, paths),
  };
}

const PREVIEW_SCAN_STATS = {
  source: 'git_index',
  files_listed: 140,
  files_classified: 140,
  vendored: 0,
  truncated: false,
  probes: 3,
  elapsed_ms: 4,
};

const previewRec = (flow: string, pack: string | null, pack_state: PackState, note: string | null = null): DetectionRecommendation => ({
  flow,
  extra_flows: [],
  tdd: flow === 'prism-tdd',
  test_strategy: flow === 'prism-tdd' ? 'tdd' : 'e2e_only',
  scaffold: null,
  domain_profile: null,
  pack,
  pack_state,
  needs_scope: false,
  note,
});

const previewCandidate = (kind: ProjectKind, score: number, ...reasons: string[]): DetectionCandidate => ({
  kind,
  subkind: null,
  score,
  reasons: reasons.map((text, i) => ({ signal: `W${i + 1}`, weight: 30 - i, text })),
});

/**
 * Browser preview of the kind detection: a folder named `detect-ask` is not clear (nothing
 * preselected), `detect-medium` is a library with a runner-up, `detect-pack` is RTL
 * whose pack is not installed, `detect-unknown` is not known; any other folder is a web app.
 */
function previewDetection(path: string): ProjectDetection {
  const base = { subkind: null, secondary: [], languages: ['TypeScript'], scan: PREVIEW_SCAN_STATS };
  if (/detect-unknown/.test(path)) {
    return { ...base, kind: 'unknown', confidence: 'low', candidates: [], recommendation: null };
  }
  if (/detect-ask/.test(path)) {
    return {
      ...base,
      kind: 'web_app',
      confidence: 'low',
      candidates: [
        previewCandidate('web_app', 40, 'a web framework or bundler (react)', 'a package.json at the top'),
        previewCandidate('cli', 40, 'a "bin" entry in package.json'),
      ],
      recommendation: null,
    };
  }
  if (/detect-medium/.test(path)) {
    return {
      ...base,
      kind: 'library',
      confidence: 'medium',
      candidates: [
        previewCandidate('library', 50, 'src/lib.rs and no program entry point'),
        previewCandidate('cli', 30, 'a Rust program entry point (src/main.rs)'),
      ],
      recommendation: previewRec('prism-tdd', null, 'not_needed'),
    };
  }
  if (/detect-pack/.test(path)) {
    return {
      ...base,
      kind: 'rtl',
      confidence: 'high',
      candidates: [previewCandidate('rtl', 100, '5 SystemVerilog source files', 'a Makefile calls the EDA tool vcs')],
      recommendation: { ...previewRec('sv-block', 'sv', 'not_installed'), extra_flows: ['sv-bugfix'] },
    };
  }
  return {
    ...base,
    kind: 'web_app',
    confidence: 'high',
    candidates: [
      previewCandidate('web_app', 85, 'a web framework or bundler (react)', 'a web build config (vite.config.ts)'),
    ],
    recommendation: previewRec('prism-e2e', null, 'not_needed'),
  };
}

/**
 * Browser preview of what a scan leaves out: a folder named `huge` is over the safety limit
 * (`drivers` is cut), a path filter leaves out everything else, and a folder named `collide`
 * holds two paths that differ only by letter case.
 */
function previewScanReport(path: string, paths: string[]): Partial<ProjectDossier> {
  const limit = 30_000;
  const report: Partial<ProjectDossier> = { via_git: true, paths, case_collisions: [], case_collision_total: 0 };
  if (/huge/.test(path)) {
    report.truncated = true;
    report.total_files = limit + 612;
    report.scanned_files = limit;
    report.left_out = [
      { folder: 'drivers', files: 480, why: 'past the safety limit' },
      { folder: 'tools', files: 132, why: 'past the safety limit' },
    ];
  } else {
    report.truncated = false;
    report.total_files = 140;
    report.scanned_files = 140;
    report.left_out = [];
  }
  if (paths.length > 0) {
    report.scanned_files = 40;
    report.left_out = [
      ...(report.left_out ?? []),
      { folder: 'arch', files: 70, why: 'outside the folders you chose' },
      { folder: '(top level)', files: 30, why: 'outside the folders you chose' },
    ];
  }
  if (/collide/.test(path)) {
    report.case_collisions = ['include/Foo.h  and  include/foo.h'];
    report.case_collision_total = 1;
  }
  return report;
}

/** The model picker's list: one sorted entry per model (no alias and id twice). */
export async function listModelEntries(
  refresh = false,
  workspaceRoot?: string,
  harnessOverride?: string,
  cacheOnly = false,
  /** Ids the person typed by hand. */
  typed: string[] = [],
): Promise<ModelEntry[]> {
  if (isTauriRuntime()) {
    return invoke<ModelEntry[]>('list_model_entries', {
      refresh,
      harnessOverride: harnessOverride ?? null,
      workspaceRoot: workspaceRoot ?? null,
      cacheOnly,
      typed,
    });
  }
  const catalog = await listAvailableModels(refresh, workspaceRoot, harnessOverride, cacheOnly);
  if (catalog.harness !== 'claude') {
    // The browser preview pretends one other tool is installed, with one local model.
    return [
      {
        id: PREVIEW_OTHER_MODEL,
        display_name: 'Qwen3 Coder',
        family: 'other' as const,
        harness: catalog.harness,
        source: 'detected' as const,
        found: true,
      },
    ];
  }
  const discovered = new Set(catalog.discovered_models);
    const ids = [...new Set([...catalog.effective_models, ...typed])];
  const familyOf = (id: string) => /(haiku|sonnet|opus|fable)/.exec(id)?.[1] ?? 'other';
  const full = ids.filter((id) => id.startsWith('claude-'));
  const entries = ids
    .filter((id) => id.startsWith('claude-') || !full.some((f) => familyOf(f) === id))
    .map((id) => ({
      id,
      display_name: modelDisplayName(id),
      family: familyOf(id) as ModelEntry['family'],
      harness: catalog.harness,
      source: (typed.includes(id) ? 'typed' : discovered.has(id) ? 'detected' : 'configured') as ModelSource,
      found: discovered.has(id) || CLAUDE_PREVIEW_MODEL_IDS.includes(id),
    }));
  const rank = ['haiku', 'sonnet', 'opus', 'fable', 'other'];
  return entries.sort(
    (x, y) => rank.indexOf(x.family) - rank.indexOf(y.family) || y.id.localeCompare(x.id),
  );
}

/** Which agent CLIs are installed (cached briefly on the app side; `fresh` looks again). Tools the project's settings give a path for are found there. */
export async function detectHarnesses(fresh = false, workspaceRoot?: string): Promise<HarnessInfo[]> {
  if (isTauriRuntime()) {
    return invoke<HarnessInfo[]>('detect_harnesses', { fresh, workspaceRoot: workspaceRoot ?? null });
  }
  previewFail('detect');
  // Browser tests: `window.__PRISM_PREVIEW_DETECT_DELAY_MS` makes the tool search slow enough to see its loader.
  const detectMs = Number((window as unknown as { __PRISM_PREVIEW_DETECT_DELAY_MS?: number }).__PRISM_PREVIEW_DETECT_DELAY_MS ?? 0);
  if (detectMs > 0) await new Promise((resolve) => setTimeout(resolve, detectMs));
  // The browser preview: a tool whose binary path the settings name counts as found there.
  const configured = (name: string): string | null => {
    const cfg = getBrowserWorkspace(workspaceRoot).config;
    const own = cfg.harnesses?.[name]?.binary_path?.trim();
    if (own) return own;
    return cfg.harness.active === name ? cfg.harness.binary_path?.trim() || null : null;
  };
  const tool = (name: string, display_name: string, found: boolean, version: string | null, experimental: boolean) => {
    const path = configured(name);
    return {
      name,
      display_name,
      found: found || Boolean(path),
      version: found ? version : path ? '1.0.0' : null,
      path: found ? `/usr/local/bin/${name}` : path,
      experimental,
    };
  };
  return [
    tool(STARTER_HARNESS, 'Claude Code', true, '2.1.4', false),
    tool('opencode', 'OpenCode', true, '0.3.1', true),
    tool('codex', 'Codex', false, null, true),
    tool('pi', 'Pi', false, null, true),
  ];
}

/** What code navigation can use on this computer: ripgrep, universal-ctags (bundled, downloaded, set in `[nav]` or on PATH) and the language servers that were found. */
export async function detectNavTools(paths: { rg_path?: string | null; ctags_path?: string | null } = {}): Promise<NavTool[]> {
  if (isTauriRuntime()) return invoke<NavTool[]>('detect_nav_tools', { rgPath: paths.rg_path || null, ctagsPath: paths.ctags_path || null });
  // The browser preview: `window.__PRISM_PREVIEW_NAV_TOOLS` (a list of NavTool) stands in for the machine.
  const set = (window as unknown as { __PRISM_PREVIEW_NAV_TOOLS?: NavTool[] }).__PRISM_PREVIEW_NAV_TOOLS;
  if (set) return set.map((t) => ({ ...t }));
  const tool = (id: string, name: string, found: boolean): NavTool => ({
    id,
    name,
    kind: 'tool',
    found,
    version: found ? '1.0' : null,
    path: found ? `/opt/prism/tools/${id}` : null,
    purpose: '',
    source: found ? 'bundled' : null,
    source_label: found ? 'bundled with PRISM' : '',
    can_download: !found,
    download_version: found ? '' : '1.0',
    download_url: found ? '' : `https://github.com/example/${id}/releases/download/1.0/${id}.tar.gz`,
    download_license: found ? '' : id === 'ctags' ? 'GPL-2.0-or-later' : 'MIT OR Unlicense',
    download_folder: found ? '' : '/home/me/.local/share/prism/tools/1.0',
  });
  const server = (id: string, found: boolean): NavTool => ({
    id,
    name: id,
    kind: 'language_server',
    found,
    version: null,
    path: found ? `/usr/bin/${id}` : null,
    purpose: 'Available for exact navigation (later). PRISM does not use it yet.',
    source: null,
    source_label: '',
    can_download: false,
    download_version: '',
    download_url: '',
    download_license: '',
    download_folder: '',
  });
  return [
    tool('rg', 'ripgrep', true),
    tool('ctags', 'universal-ctags', false),
    server('rust-analyzer', true),
    server('clangd', true),
    server('csharp-ls', false),
  ];
}

/** Downloads the pinned ripgrep or universal-ctags into PRISM's own tools folder (hash-checked, no administrator rights). Only after the person confirmed. */
export async function downloadNavTool(id: string): Promise<string> {
  if (isTauriRuntime()) return invoke<string>('download_nav_tool', { id });
  // The browser preview: the download "works" and the tool is found afterwards, as a downloaded one.
  const w = window as unknown as { __PRISM_PREVIEW_NAV_TOOLS?: NavTool[]; __PRISM_PREVIEW_NAV_DOWNLOADED?: string[]; __PRISM_PREVIEW_NAV_DOWNLOAD_FAILS?: string };
  if (w.__PRISM_PREVIEW_NAV_DOWNLOAD_FAILS) throw new Error(w.__PRISM_PREVIEW_NAV_DOWNLOAD_FAILS);
  w.__PRISM_PREVIEW_NAV_DOWNLOADED = [...(w.__PRISM_PREVIEW_NAV_DOWNLOADED ?? []), id];
  const tools = await detectNavTools();
  w.__PRISM_PREVIEW_NAV_TOOLS = tools.map((t) =>
    t.id === id
      ? { ...t, found: true, can_download: false, version: '1.0', path: `/home/me/.local/share/prism/tools/1.0/${id}`, source: 'downloaded', source_label: 'downloaded by PRISM' }
      : t,
  );
  return 'Downloaded.';
}

/** Is this computer ready for a new project: Claude Code, Git, the GitHub CLI, other AI tools. Never calls a model. */
export async function checkComputer(fresh = false, workspaceRoot?: string): Promise<ComputerCheck> {
  if (isTauriRuntime()) {
    return invoke<ComputerCheck>('check_computer', { fresh, workspaceRoot: workspaceRoot ?? null });
  }
  // The browser preview: `window.__PRISM_PREVIEW_COMPUTER` (a partial ComputerCheck) stands in for the machine.
  const set = (window as unknown as { __PRISM_PREVIEW_COMPUTER?: Partial<ComputerCheck> }).__PRISM_PREVIEW_COMPUTER ?? {};
  const tools = await detectHarnesses(fresh, workspaceRoot);
  const claude = tools.find((t) => t.name === STARTER_HARNESS);
  return {
    claude: set.claude ?? {
      found: Boolean(claude?.found),
      version: claude?.version ?? null,
      path: claude?.path ?? null,
      signed_in: claude?.found ? true : null,
    },
    git: set.git ?? { found: true, version: '2.47.0', signed_in: null },
    gh: set.gh ?? {
      found: Boolean(previewGithub().gh?.installed),
      version: previewGithub().gh?.installed ? '2.62.0' : null,
      signed_in: previewGithub().gh?.installed ? Boolean(previewGithub().gh?.signed_in) : null,
    },
    others: set.others ?? tools.filter((t) => t.name !== STARTER_HARNESS),
  };
}

// The wizard's draft. The desktop app keeps it in a file in its configuration folder; the browser
// preview keeps it in memory for the life of the page (never in localStorage).
let previewWizardDraft: WizardDraft | null = null;

export async function saveWizardDraft(draft: WizardDraft): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('save_wizard_draft', { draft });
  previewWizardDraft = JSON.parse(JSON.stringify(draft)) as WizardDraft;
}

export async function loadWizardDraft(): Promise<WizardDraft | null> {
  if (isTauriRuntime()) {
    const found = await invoke<WizardDraft | null>('load_wizard_draft');
    return found && found.version === 1 ? found : null;
  }
  return previewWizardDraft;
}

export async function clearWizardDraft(): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('clear_wizard_draft');
  previewWizardDraft = null;
  previewWizardPlanFile = null;
}

// Preview only: the projects Your projects remembers beyond the sample ones, and the ones taken off the list.
let previewRecentPaths: string[] = [];
const previewForgotten = new Set<string>();
/** Preview: the folder was moved or deleted. */
const previewFolderGone = (path: string): boolean => /gone|deleted/.test(path);

function previewSeedRecents(): void {
  // `?preview=recents`: a project whose folder is gone is on the list.
  if (previewScenario() === 'recents' && !previewRecentPaths.includes('/home/demo/deleted-notes')) {
    previewRecentPaths = ['/home/demo/deleted-notes', ...previewRecentPaths];
  }
}

/** The recent projects and the last-opened one. */
export async function getRecentProjects(): Promise<RecentProjects> {
  if (isTauriRuntime()) {
    return invoke<RecentProjects>('get_recent_projects');
  }
  return { recent: [], last: null };
}

/** The cards on Your projects: remembered projects first, each with its live status. */
export async function listYourProjects(): Promise<ProjectCard[]> {
  if (isTauriRuntime()) {
    return invoke<ProjectCard[]>('list_your_projects');
  }
  previewFail('list_your_projects');
  await previewDelay();
  // `?preview=noprojects`: nothing is listed on Your projects.
  if (previewScenario() === 'noprojects') return [];
  previewSeedRecents();
  const known = [...browserWorkspaces.values()].map(summarizeBrowserWorkspace);
  const cards: ProjectCard[] = [];
  for (const path of previewRecentPaths) {
    if (previewForgotten.has(path)) continue;
    const summary = known.find((k) => k.workspace_root === path) ?? null;
    cards.push({
      path,
      name: summary?.project_name ?? path.split('/').filter(Boolean).pop() ?? path,
      exists: !previewFolderGone(path),
      summary: previewFolderGone(path) ? null : summary,
      problem: null,
    });
  }
  for (const summary of known) {
    if (previewForgotten.has(summary.workspace_root) || cards.some((c) => c.path === summary.workspace_root)) continue;
    cards.push({ path: summary.workspace_root, name: summary.project_name, exists: true, summary, problem: null });
  }
  return cards;
}

export async function forgetRecentProject(project: string): Promise<RecentProjects> {
  if (isTauriRuntime()) {
    return invoke<RecentProjects>('forget_recent_project', { project });
  }
  previewFail('forget_recent_project');
  previewForgotten.add(project);
  previewRecentPaths = previewRecentPaths.filter((p) => p !== project);
  return { recent: [], last: null };
}

/** Opens the project that was open last; null when there is none (or its folder is gone). */
export async function reopenLastProject(): Promise<WorkspaceSnapshot | null> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSnapshot | null>('reopen_last_project');
  }
  // `?preview=reopen-last`: the project that was open last is the second sample one.
  if (previewScenario() === 'reopen-last' && previewStartupLoadFailed) {
    const record = browserWorkspaces.get(secondaryWorkspaceRoot);
    if (record) {
      record.is_open = true;
      activeBrowserWorkspaceRoot = secondaryWorkspaceRoot;
      previewForgotten.delete(secondaryWorkspaceRoot);
      return buildBrowserSnapshot(record);
    }
  }
  return null;
}

/** Shows a project's folder in the system file manager (the opener plugin; nothing in the preview). */
export async function revealProjectFolder(path: string): Promise<void> {
  if (!isTauriRuntime()) {
    previewFail('reveal_project_folder');
    (window as unknown as { __prismRevealed?: string[] }).__prismRevealed = [
      ...((window as unknown as { __prismRevealed?: string[] }).__prismRevealed ?? []),
      path,
    ];
    return;
  }
  const { revealItemInDir } = await import('@tauri-apps/plugin-opener');
  await revealItemInDir(path);
}

export async function generateProjectPlan(
  request: GenerateProjectPlanRequest,
  workspaceRoot?: string,
  resume = false,
): Promise<GeneratedProjectPlan> {
  if (isTauriRuntime()) {
    return invoke<GeneratedProjectPlan>('generate_project_plan', {
      request,
      resume,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewWizardPlan.requests.push({ request: structuredClone(request), resume });
  const mode = previewWizardPlanMode();
  if (mode === 'manual') {
    return new Promise<GeneratedProjectPlan>((resolve, reject) => {
      previewWizardPlan.pending = { resolve, reject, request };
    });
  }
  if (mode === 'fail') {
    throw new Error('Claude Code ran out of usage while breaking down area 5 of 6.');
  }
  return previewGeneratedPlan(request, workspaceRoot);
}

/** The plan the browser preview's planner returns for a wizard request. */
function previewGeneratedPlan(
  request: GenerateProjectPlanRequest,
  workspaceRoot?: string,
): GeneratedProjectPlan {
  const record = getBrowserWorkspace(workspaceRoot);
  const projectId =
    request.project_name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '') || 'new-prism-project';
  const workflows = request.core_workflows
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  const imported = Boolean(request.import_root);
  const titles = [
    ...(imported && !/real-e2e/.test(request.import_root ?? '')
      ? ['Build an end-to-end test that drives the real app']
      : []),
    ...(workflows.length > 0 ? workflows : ['Core workflow']),
  ];
  const dag: TicketDag = {
    project_id: projectId,
    project_name: request.project_name,
    domain_profile: 'ui_ux_app',
    architectural_layers: ['Core Engine', 'Document Services', 'UI / Viewport'],
    output_layers: ['UI / Viewport'],
    tickets: titles.map((wf, idx) => ({
      id: `T0${idx + 1}`,
      title: wf,
      description: previewMarkdownOn()
        ? FIXTURE_PLACE
        : `A ticket for ${wf} under constraints: ${request.constraints}.`,
      ...(previewMarkdownOn() ? { acceptance_criteria: [FIXTURE_PLACE] } : {}),
      status: 'queued',
      depends_on: idx === 0 ? [] : ['T01'],
      layers_impacted: ['Core Engine', 'UI / Viewport'],
      implementation_state: 'make_it_red',
      model_assignment: {
        model: request.execution_model || 'inkling-2-mini',
        rationale: 'Fast building model assigned for this ticket.',
        user_override: false,
        context_tokens: 0,
      },
      worktree_branch: null,
      milestone_id: 'm1-core',
    })),
    milestones: [
      {
        id: 'm1-core',
        version: 'v0.1.0',
        label: 'Initial Release',
        required_tickets: titles.map((_, idx) => `T0${idx + 1}`),
        vision_e2e_passed: false,
        stable_git_tag: null,
        standup_review_artifact: null,
      },
    ],
  };
  return {
    model: request.planning_model,
    harness: record.config.harness.active,
    summary: `Wrote the specification and ${dag.tickets.length} ticket(s) on ${request.planning_model}.`,
    ...(previewMarkdownOn()
      ? { warnings: [{ code: 'sample', subject: 'T01', message: FIXTURE_PLACE }] }
      : {}),
    prd_markdown: previewMarkdownOn()
      ? `# Specification — ${request.project_name}\n\n${FIXTURE_PLACE}`
      : `# Specification — ${request.project_name}\n\n## Overview\n${request.target_user}\n\n## Workflows\n${workflows.map((w) => `- ${w}`).join('\n')}\n`,
    dag,
    qa_required_commands: imported
      ? ['npm run build', 'npm run lint', 'npm test', 'npm run test:e2e']
      : ['npm test'],
    launch_config: null,
    stack: imported
      ? 'TypeScript, React, Vite (existing)'
      : /electron/i.test(request.constraints)
        ? 'Electron'
        : 'Rust with Tauri',
    stack_justification: 'A single self-contained executable.',
    budget: record.config.budget?.enabled === false ? null : previewProposal(),
    proposals: previewScenario() === 'suggestions' ? previewProposals() : { checks: [], questions: [] },
    spec_record: { checks: [], decisions: [], clarifications: request.clarifications ?? [] },
    setup_commands: ['npm ci'],
    prerequisites: [
      { name: 'Rust toolchain', check: 'cargo --version', install_hint: 'Install Rust from rustup.rs.' },
      {
        name: 'WebView libraries',
        check: 'pkg-config --exists webkit2gtk-4.1',
        install_hint: 'Install the WebKitGTK development package with your system package manager.',
      },
    ],
  };
}


/**
 * Browser preview: the new-project wizard's planner. `?plan=manual` leaves planning running until a
 * test finishes or fails it through `window.__PRISM_PREVIEW_PLAN`; `?plan=fail` fails at once.
 */
interface PreviewWizardPlanState {
  requests: { request: GenerateProjectPlanRequest; resume: boolean }[];
  cancelCalls: number;
  pending: {
    resolve: (plan: GeneratedProjectPlan) => void;
    reject: (err: Error) => void;
    request: GenerateProjectPlanRequest;
  } | null;
  /** Calls of the planner after the plan (the answers written in, sharper wording), with the tool they named. */
  later: { kind: 'decisions' | 'rewrites'; harness: string | null; planningModel?: string | null }[];
}
const previewWizardPlan: PreviewWizardPlanState = { requests: [], cancelCalls: 0, pending: null, later: [] };
let previewWizardPlanFile: unknown = null;

function previewWizardPlanMode(): string | null {
  try {
    return new URLSearchParams(window.location.search).get('plan');
  } catch {
    return null;
  }
}

if (!isTauriRuntime() && typeof window !== 'undefined') {
  (window as unknown as { __PRISM_PREVIEW_PLAN?: unknown }).__PRISM_PREVIEW_PLAN = {
    get requests() {
      return previewWizardPlan.requests;
    },
    get cancelCalls() {
      return previewWizardPlan.cancelCalls;
    },
    get later() {
      return previewWizardPlan.later;
    },
    get kept() {
      return previewWizardPlanFile;
    },
    emit: (progress: PlanProgressEvent['progress']) => emitPreviewProgress(progress),
    finish: (overrides?: Partial<GeneratedProjectPlan>) => {
      const pending = previewWizardPlan.pending;
      if (!pending) return;
      previewWizardPlan.pending = null;
      pending.resolve({ ...previewGeneratedPlan(pending.request), ...overrides });
    },
    fail: (message: string) => {
      const pending = previewWizardPlan.pending;
      if (!pending) return;
      previewWizardPlan.pending = null;
      pending.reject(new Error(message));
    },
  };
}

/** Stop planning the new project: it ends before its next planner call and nothing is written. */
export async function cancelProjectPlan(): Promise<void> {
  if (isTauriRuntime()) {
    await invoke<void>('cancel_project_plan');
    return;
  }
  previewWizardPlan.cancelCalls += 1;
  const pending = previewWizardPlan.pending;
  previewWizardPlan.pending = null;
  pending?.reject(new Error('Planning was cancelled.'));
}

/** Keeps the finished plan next to the wizard's draft. */
export async function saveWizardPlan(plan: unknown): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('save_wizard_plan', { plan });
  previewWizardPlanFile = JSON.parse(JSON.stringify(plan));
}

export async function loadWizardPlan(): Promise<unknown | null> {
  if (isTauriRuntime()) return invoke<unknown | null>('load_wizard_plan');
  return previewWizardPlanFile;
}

/** Browser preview (`?preview=suggestions`): what the planner proposes for the person to look at. */
function previewProposals(): PlanProposals {
  return {
    checks: [
      { text: 'Open a 50-page PDF, and the first page appears in under 2 seconds.', why: 'Opening a file is the first thing anyone does.' },
      { text: 'Merge two PDFs, and the result has all pages in the order you chose.', why: 'Merging must never lose or shuffle pages.' },
      { text: 'Fill in a form field, save, reopen, and your text is still there.', why: 'Saved work has to survive.' },
      { text: 'Rotate a page, save, and it stays rotated when reopened.', why: 'Page changes should stick.' },
      { text: 'Search for a word, and every page that has it is listed.', why: 'Finding text is how long files get used.' },
    ],
    questions: [
      {
        question: 'What should happen when a PDF is password-protected?',
        why: 'People meet this on the first day, and the answer changes how opening works.',
        options: ['Ask for the password', 'Refuse to open it', 'Open it read-only'],
      },
      {
        question: 'What should happen when two PDFs have different page sizes?',
        why: 'Merging mixes sizes, and a wrong choice looks broken.',
        options: ["Keep each page's size", "Scale every page to the first file's size"],
      },
      {
        question: 'What should happen when a file is too damaged to open?',
        why: 'A clear message beats a blank window.',
        options: ['Show what went wrong and offer to try repairing it', 'Show a short error and stay on the home screen'],
      },
    ],
  };
}

/** Browser preview stand-in for the Rust pre-filter (`.prism/plan/vague-words.toml`). */
const PREVIEW_VAGUE = /\b(fast|quick(ly)?|easy|easily|simple|modern|good|great|nice|clean|intuitive|smooth)\b|\blike [A-Z]/;
const PREVIEW_MEASURABLE = /\d|\b(under|within|at least|at most|percent|seconds?)\b/i;

export async function suggestRewrites(
  projectName: string,
  answers: VagueAnswer[],
  alreadyUsed: number,
  workspaceRoot?: string,
  /** The wizard's own tool and planning model: set, they are used instead of the open project's. */
  wizard?: { harness: string; planningModel: string },
): Promise<RewriteSuggestion[]> {
  if (isTauriRuntime()) {
    return invoke<RewriteSuggestion[]>('suggest_rewrites', {
      projectName,
      answers,
      alreadyUsed,
      harness: wizard?.harness ?? null,
      planningModel: wizard?.planningModel ?? null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewWizardPlan.later.push({
    kind: 'rewrites',
    harness: wizard?.harness ?? null,
    planningModel: wizard?.planningModel ?? null,
  });
  if (previewScenario() !== 'suggestions') return [];
  const room = Math.max(0, 3 - alreadyUsed);
  return answers
    .filter((a) => PREVIEW_VAGUE.test(a.text) && !PREVIEW_MEASURABLE.test(a.text))
    .slice(0, room)
    .map((a) => {
      const term = (a.text.match(PREVIEW_VAGUE)?.[0] ?? 'vague').toLowerCase();
      return {
        field: a.field,
        original: a.text,
        vague_terms: [term],
        why: `"${term}" has no number or result to check.`,
        rewrites: [
          `${a.text.replace(/[.\s]+$/, '')}: opening a 50-page file shows page one in under 2 seconds.`,
          `${a.text.replace(/[.\s]+$/, '')}: every button responds in under 100 ms.`,
        ],
      };
    });
}

/**
 * Browser preview of "Add features". Planning replays the real stages' events on a timer; with
 * `?inc=manual` a test drives them by hand through `window.__PRISM_PREVIEW_INCREMENT`, and with
 * `?inc=fail` planning stops part-way. The calls it receives are kept there for the tests.
 */
interface PreviewIncrementState {
  listeners: Set<(event: PlanProgressEvent) => void>;
  requests: IncrementRequest[];
  applies: {
    plan: IncrementPlan;
    decisions: PlanDecisions | null;
    startRun: boolean;
    consumed: string[];
  }[];
  cancelCalls: number;
  pending: {
    resolve: (plan: IncrementPlan) => void;
    reject: (err: Error) => void;
    request: IncrementRequest;
  } | null;
}
const previewIncrement: PreviewIncrementState = {
  listeners: new Set(),
  requests: [],
  applies: [],
  cancelCalls: 0,
  pending: null,
};

function previewIncrementMode(): string | null {
  try {
    return new URLSearchParams(window.location.search).get('inc');
  } catch {
    return null;
  }
}

function emitPreviewProgress(progress: PlanProgressEvent['progress'], message = '') {
  for (const handler of [...previewIncrement.listeners]) handler({ message, progress });
}

/** The plan the preview "planner" returns for `request` against the open project. */
function previewIncrementPlan(
  request: IncrementRequest,
  workspaceRoot: string | undefined,
  overrides: Partial<IncrementPlan> = {},
): IncrementPlan {
  const record = getBrowserWorkspace(workspaceRoot);
  const last = record.dag.tickets
    .map((t) => Number(/^T(\d+)$/.exec(t.id)?.[1] ?? 0))
    .reduce((a, b) => Math.max(a, b), 0);
  const id = (n: number) => `T${String(last + n).padStart(2, '0')}`;
  const model = request.execution_model || 'claude-haiku-5-5';
  const verified = record.dag.tickets.filter((t) => t.status === 'verified').map((t) => t.id);
  const ticket = (n: number, title: string, deps: string[], criteria: string[]): Ticket => ({
    id: id(n),
    title,
    description: `${title}: ${request.description.trim()}`,
    status: 'queued',
    depends_on: deps,
    layers_impacted: record.dag.architectural_layers.slice(0, 2),
    implementation_state: 'make_it_red',
    model_assignment: { model, rationale: 'Preview slice.', user_override: false, context_tokens: 0 },
    worktree_branch: null,
    milestone_id: null,
    acceptance_criteria: criteria,
  });
  const fromNote = /Also do these, from earlier notes:/.test(request.description);
  const tickets = [
    ticket(1, 'Draw a signature and keep it', verified.slice(0, 1), [
      'A drawn signature is still there after closing and reopening the app',
    ]),
    ticket(2, 'Place a signature on a page', [id(1), ...verified.slice(2, 3)], [
      'A signature can be moved and resized on any page',
    ]),
    ...(fromNote
      ? [ticket(3, 'Check tile sharpness at 200% zoom', verified.slice(2, 3), ['Tiles stay sharp at 200% zoom'])]
      : []),
  ];
  return {
    milestone_label: 'Sign documents',
    tickets,
    prerequisite_for: [],
    spec_addendum:
      (previewMarkdownOn() ? FIXTURE_PLACE + '\n\n' : '') +
      'People can sign a PDF without printing it. A signature is **drawn once** with the mouse or a pen, kept, and placed on any page.\n\n' +
      '- Draw a signature, or pick a saved one.\n- Place it on a page, then move and resize it.\n\n' +
      '### Done when\n\n- A signed file opens in another PDF reader with the signature in place.\n' +
      `\n${request.description.trim()}\n`,
    decisions: { checks: [], decisions: [] },
    proposals:
      previewScenario() === 'suggestions'
        ? previewProposals()
        : {
            checks: [],
            questions: [
              {
                question: 'What should happen when the PDF is locked against changes?',
                why: 'Some files cannot be edited.',
                options: ['Say why it cannot be signed', 'Offer to save a signed copy'],
              },
            ],
          },
    budget_estimate: {
      lines: [{ item: 'vertical', count: tickets.length, each_usd: 0.41, usd: 0.82 }],
      total_usd: 5,
      low_usd: 4,
      high_usd: 6,
      proposed_usd: 6,
      confidence: 0.35,
      source: 'defaults',
      history_tickets: 0,
      price_basis: null,
    },
    warnings: [
      {
        code: 'touches_finished_work',
        subject: id(2),
        message: `${id(2)} changes how pages are drawn, which a finished ticket already built.`,
      },
    ],
    planning_calls: [],
    ...overrides,
  };
}

if (!isTauriRuntime() && typeof window !== 'undefined') {
  (window as unknown as { __PRISM_PREVIEW_INCREMENT?: unknown }).__PRISM_PREVIEW_INCREMENT = {
    get requests() {
      return previewIncrement.requests;
    },
    get applies() {
      return previewIncrement.applies;
    },
    get cancelCalls() {
      return previewIncrement.cancelCalls;
    },
    emit: (progress: PlanProgressEvent['progress']) => emitPreviewProgress(progress),
    finish: (overrides?: Partial<IncrementPlan>) => {
      const pending = previewIncrement.pending;
      if (!pending) return;
      previewIncrement.pending = null;
      pending.resolve(previewIncrementPlan(pending.request, undefined, overrides));
    },
    fail: (message: string) => {
      const pending = previewIncrement.pending;
      if (!pending) return;
      previewIncrement.pending = null;
      pending.reject(new Error(message));
    },
  };
}

/**
 * "Add to this project": plan a new release against the open project's plan. Emits the same
 * `plan-progress` events as the wizard's planning. Nothing is written until `applyProjectIncrement`.
 * `cancelProjectIncrement` stops it before its next planner call.
 */
export async function planProjectIncrement(
  request: IncrementRequest,
  workspaceRoot?: string,
): Promise<IncrementPlan> {
  if (isTauriRuntime()) {
    return invoke<IncrementPlan>('plan_project_increment', {
      request,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (request.description.trim() === '') {
    throw new Error('Say what you want to add.');
  }
  previewIncrement.requests.push(structuredClone(request));
  const mode = previewIncrementMode();
  if (mode === 'manual') {
    return new Promise<IncrementPlan>((resolve, reject) => {
      previewIncrement.pending = { resolve, reject, request };
    });
  }
  const wait = (ms: number) => new Promise((r) => window.setTimeout(r, ms));
  const cancelled = () => previewIncrement.pending === null;
  const gate = new Promise<never>((_, reject) => {
    previewIncrement.pending = { resolve: () => undefined, reject, request };
  });
  const run = (async () => {
    const steps: PlanProgressEvent['progress'][] = [
      { stage: 'outline_started', model: 'claude-sonnet-5-5' },
      { stage: 'outline_ready', epics: 2, milestones: 1 },
      { stage: 'epic_started', index: 1, total: 2, epic_id: 'N1', title: 'Signing' },
      { stage: 'epic_done', completed: 1, total: 2, epic_id: 'N1', slices: 1 },
      { stage: 'epic_started', index: 2, total: 2, epic_id: 'N2', title: 'Saved signatures' },
      { stage: 'epic_done', completed: 2, total: 2, epic_id: 'N2', slices: 1 },
    ];
    for (const step of steps) {
      await wait(120);
      if (cancelled()) throw new Error('Planning was cancelled.');
      emitPreviewProgress(step);
      if (mode === 'fail' && step.stage === 'epic_started') {
        throw new Error('Claude Code ran out of usage while breaking the new work into tickets.');
      }
    }
    await wait(120);
    emitPreviewProgress({ stage: 'merged', slices: 2, milestones: 1, warnings: 1 });
    return previewIncrementPlan(request, workspaceRoot);
  })();
  try {
    return await Promise.race([run, gate]);
  } finally {
    previewIncrement.pending = null;
  }
}

/** Stop planning an addition: it ends before its next planner call and nothing is written. */
export async function cancelProjectIncrement(): Promise<void> {
  if (isTauriRuntime()) {
    await invoke<void>('cancel_project_increment');
    return;
  }
  previewIncrement.cancelCalls += 1;
  const pending = previewIncrement.pending;
  previewIncrement.pending = null;
  pending?.reject(new Error('Planning was cancelled.'));
}

/** The version the next milestone gets: the next minor release after the highest one. */
export function nextMilestoneVersion(milestones: { version: string }[]): string {
  let best: [number, number] | null = null;
  for (const m of milestones) {
    const match = /^v?(\d+)(?:\.(\d+))?/i.exec(m.version.trim());
    if (!match) continue;
    const cur: [number, number] = [Number(match[1]), Number(match[2] ?? 0)];
    if (!best || cur[0] > best[0] || (cur[0] === best[0] && cur[1] > best[1])) best = cur;
  }
  return best ? `v${best[0]}.${best[1] + 1}.0` : `v0.${milestones.length + 1}.0`;
}

/**
 * Add a planned increment to the project. `decisions` (the person's checks and answers) replace the
 * plan's; with `startRun` a run starts when none is active (an active run queues it instead).
 * `consumedFeedbackIds` are waiting notes that were planned as part of it: they leave the queue.
 */
export async function applyProjectIncrement(
  plan: IncrementPlan,
  decisions: PlanDecisions | null,
  startRun: boolean,
  workspaceRoot?: string,
  consumedFeedbackIds: string[] = [],
): Promise<ApplyIncrementResult> {
  if (isTauriRuntime()) {
    return invoke<ApplyIncrementResult>('apply_project_increment', {
      plan,
      decisions,
      startRun,
      workspaceRoot: workspaceRoot ?? null,
      consumedFeedbackIds,
    });
  }
  previewIncrement.applies.push({
    plan: structuredClone(plan),
    decisions: decisions ? structuredClone(decisions) : null,
    startRun,
    consumed: [...consumedFeedbackIds],
  });
  const record = getBrowserWorkspace(workspaceRoot);
  const milestoneId = `M${record.dag.milestones.length + 1}`;
  const running = record.run_state.status === 'running';
  const version = nextMilestoneVersion(record.dag.milestones);
  record.feedback_queue = record.feedback_queue.map((item) =>
    consumedFeedbackIds.includes(item.id) ? { ...item, status: 'dispatched' } : item,
  );
  const now = Math.floor(Date.now() / 1000);
  const newTickets = plan.tickets.map((t) => ({ ...t, milestone_id: milestoneId }));
  // A running build adds the work at its next safe point: the plan is left as it is until then.
  if (!running) {
    record.dag.milestones.push({
      id: milestoneId,
      version,
      label: plan.milestone_label,
      required_tickets: plan.tickets.map((t) => t.id),
      vision_e2e_passed: false,
      stable_git_tag: null,
      standup_review_artifact: null,
    });
    record.dag.tickets.push(...newTickets);
    for (const t of newTickets) {
      record.run_state.tickets[t.id] = {
        ticket_id: t.id,
        status: 'queued',
        resolved_model: t.model_assignment.model,
        worktree_branch: null,
        worktree_path: null,
        context_tokens: 0,
        attempts: 0,
        escalation: null,
      };
    }
    if (record.run_state.status === 'completed') record.run_state.status = 'paused';
    if (startRun) record.run_state.status = 'running';
  }
  record.run_state.updated_at_epoch_secs = now;
  const mode: ApplyIncrementResult['mode'] = running ? 'queued' : 'written';
  return {
    mode,
    commit: mode === 'written' ? 'abc1234' : null,
    run_started: !running && startRun,
    message: running
      ? 'A run is active; it adds the new work at its next safe point.'
      : startRun
        ? 'Run started.'
        : 'Added to the plan.',
  };
}

/** Add what the person confirmed to a generated plan (specification and slice criteria). */
export async function applyPlanDecisions(
  plan: GeneratedProjectPlan,
  decisions: PlanDecisions,
  workspaceRoot?: string,
  /** The wizard's own tool: set, it is used instead of the open project's. */
  wizard?: { harness: string },
): Promise<GeneratedProjectPlan> {
  if (isTauriRuntime()) {
    return invoke<GeneratedProjectPlan>('apply_plan_decisions', {
      plan,
      decisions,
      harness: wizard?.harness ?? null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  previewWizardPlan.later.push({ kind: 'decisions', harness: wizard?.harness ?? null });
  const next = structuredClone(plan);
  const lines: string[] = [];
  if (decisions.checks.length > 0) {
    lines.push('', "## How we'll know it works");
    for (const c of decisions.checks) {
      lines.push(
        `- ${c.text} (source: ${c.source}${c.user_will_verify ? '; the person will check this one in the final walkthrough' : ''})`,
      );
    }
  }
  if (decisions.decisions.length > 0) {
    lines.push('', '## Decisions and edge cases');
    for (const d of decisions.decisions) {
      lines.push(`- Question: ${d.question}`, `  - Choice: ${d.choice}`, `  - user_decided: ${d.user_decided}`);
    }
  }
  next.prd_markdown = `${plan.prd_markdown.trimEnd()}\n${lines.join('\n')}\n`;
  const first = next.dag.tickets[0] as unknown as { acceptance_criteria?: string[] } | undefined;
  if (first) {
    first.acceptance_criteria = [
      ...(first.acceptance_criteria ?? []),
      ...decisions.decisions.map((d) => `When ${d.question.replace(/^What should happen when /, '').replace(/\?$/, '')}, then: ${d.choice}`),
    ].slice(0, 3);
  }
  next.spec_record = {
    checks: decisions.checks,
    decisions: decisions.decisions,
    clarifications: plan.spec_record?.clarifications ?? [],
  };
  return next;
}

// ---------------------------------------------------------------------------------------------
// Spending cap
// ---------------------------------------------------------------------------------------------

function browserBudgetView(record: BrowserWorkspaceRecord): BudgetView {
  const raw = record.config.runner?.max_run_usd ?? null;
  const spent = Object.values(record.run_state.usage_by_model ?? {}).reduce(
    (sum, u) => sum + u.cost_micro_usd,
    0,
  ) / 1e6;
  const state = record.budget_state ?? { proposal: null, requests: [] };
  const niceUp = (v: number) => (v < 10 ? Math.ceil(v * 2) / 2 : v < 100 ? Math.ceil(v) : Math.ceil(v / 5) * 5);
  let raise = niceUp(Math.max(state.proposal?.high_usd ?? 0, spent * 1.25));
  if (raw !== null && raw > 0 && raise <= raw) raise = niceUp(raw * 1.25);
  const enabled = record.config.budget?.enabled !== false;
  return {
    enabled,
    mode: raw === null ? 'unset' : raw === -1 ? 'unlimited' : 'capped',
    cap_usd: raw !== null && raw > 0 ? raw : null,
    spent_usd: Math.round(spent * 100) / 100,
    run_override_usd: null,
    paused_at_cap:
      enabled &&
      record.run_state.status === 'paused' &&
      record.run_state.events.some((e) => e.event_type === 'spend_cap'),
    raise_to_usd: raise,
    proposal: enabled ? state.proposal : null,
    requests: enabled ? state.requests.filter((r) => r.status === 'pending') : [],
    problem: null,
  };
}

function setBrowserCap(record: BrowserWorkspaceRecord, usd: number) {
  if (!(usd === -1 || (Number.isFinite(usd) && usd > 0))) {
    throw new Error('Use a positive amount in USD, or -1 for unlimited.');
  }
  record.config = {
    ...record.config,
    runner: { ...(record.config.runner ?? DEFAULT_PREVIEW_RUNNER), max_run_usd: usd },
  };
}

/**
 * The skills and MCP servers the project and the AI coding tool already have. Browser preview:
 * none, unless the address has `?extras=1` (a few of each).
 */
export async function detectExtras(workspaceRoot?: string): Promise<DetectedExtras> {
  if (isTauriRuntime()) {
    return invoke<DetectedExtras>('detect_extras', { workspaceRoot: workspaceRoot ?? null });
  }
  let some = false;
  try {
    some = new URLSearchParams(window.location.search).get('extras') === '1';
  } catch {
    some = false;
  }
  return some
    ? {
        skills: [
          { name: 'grill-me', source: 'project' },
          { name: 'to-spec', source: 'tool' },
        ],
        mcp_servers: [{ name: 'filesystem', source: 'project' }],
      }
    : { skills: [], mcp_servers: [] };
}

/** The spending cap, what was spent, the planner's proposal and the open budget requests. */
export async function getBudget(workspaceRoot?: string): Promise<BudgetView> {
  if (isTauriRuntime()) {
    return invoke<BudgetView>('get_budget', { workspaceRoot: workspaceRoot ?? null });
  }
  return browserBudgetView(getBrowserWorkspace(workspaceRoot));
}

/** A person saves the cap: a positive amount in USD, or -1 for unlimited. */
export async function setRunCap(usd: number, workspaceRoot?: string): Promise<BudgetView> {
  if (isTauriRuntime()) {
    return invoke<BudgetView>('set_run_cap', { usd, workspaceRoot: workspaceRoot ?? null });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  setBrowserCap(record, usd);
  return browserBudgetView(record);
}

/** A person approves the planner's proposed cap, optionally with another amount. */
export async function approveBudgetProposal(
  usd?: number | null,
  workspaceRoot?: string,
): Promise<BudgetView> {
  if (isTauriRuntime()) {
    return invoke<BudgetView>('approve_budget_proposal', {
      usd: usd ?? null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  const amount = usd ?? record.budget_state?.proposal?.proposed_usd;
  if (amount === undefined) throw new Error('There is no proposed cap.');
  setBrowserCap(record, amount);
  return browserBudgetView(record);
}

/** The pause card's "Raise cap": sets the larger of the proposal's high end and spent x 1.25. */
export async function raiseRunCap(workspaceRoot?: string): Promise<BudgetView> {
  if (isTauriRuntime()) {
    return invoke<BudgetView>('raise_run_cap', { workspaceRoot: workspaceRoot ?? null });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  const view = browserBudgetView(record);
  setBrowserCap(record, view.raise_to_usd);
  // The preview run resumes where it paused once the cap allows it.
  return browserBudgetView(record);
}

/** Approve (optionally with another amount) or decline an agent's budget request. */
export async function decideBudgetRequest(
  id: string,
  approve: boolean,
  usd?: number | null,
  workspaceRoot?: string,
): Promise<BudgetView> {
  if (isTauriRuntime()) {
    return invoke<BudgetView>('decide_budget_request', {
      id,
      approve,
      usd: usd ?? null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  const request = record.budget_state?.requests.find((r) => r.id === id && r.status === 'pending');
  if (!request) throw new Error(`No open budget request ${id}.`);
  if (approve) setBrowserCap(record, usd ?? request.proposed_usd);
  request.status = approve ? 'approved' : 'declined';
  return browserBudgetView(record);
}

/** Settings: switch cost tracking and limits on or off. */
export async function setBudgetEnabled(enabled: boolean, workspaceRoot?: string): Promise<BudgetView> {
  if (isTauriRuntime()) {
    return invoke<BudgetView>('set_budget_enabled', { enabled, workspaceRoot: workspaceRoot ?? null });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  record.config = { ...record.config, budget: { enabled } };
  return browserBudgetView(record);
}

// ---------------------------------------------------------------------------------------------
// Model prices
// ---------------------------------------------------------------------------------------------

/** Browser preview: the prices of the three Claude families, like the models.dev excerpt. */
function previewPrice(model: string): { provider: string; price: PriceRowPrice } | null {
  const m = model.toLowerCase().replace(/^claude-agent\//, '');
  if (m.includes('opus')) return { provider: 'anthropic', price: { input: 4, output: 20, cache_read: 0.2, cache_write: 5 } };
  if (m.includes('sonnet')) return { provider: 'anthropic', price: { input: 2, output: 10, cache_read: 0.1, cache_write: 2.5 } };
  if (m.includes('haiku')) {
    return {
      provider: 'anthropic',
      price: {
        input: 0.1,
        output: 0.5,
        cache_read: 0.01,
        cache_write: 0.125,
        tiers: [{ context_over: 100000, input: 0.5, output: 2.5, cache_read: 0.05, cache_write: 0.625 }],
      },
    };
  }
  return null;
}
type PriceRowPrice = NonNullable<PricingView['rows'][number]['price']>;

let previewPricesFetchedAt: number | null = null;
/** Browser preview of `.prism/pricing.toml`: typed prices by model id. */
const previewOverrides = new Map<string, PriceRowPrice>();

function browserPricingView(record: BrowserWorkspaceRecord, refresh: 'cache' | 'stale' | 'force'): PricingView {
  const cfg = record.config.pricing ?? { source: 'models.dev' as PricingSource, url: null, refresh_hours: 24 };
  const enabled = record.config.budget?.enabled !== false;
  const online = enabled && (cfg.source === 'models.dev' || cfg.source === 'aws' || cfg.source === 'url');
  if (online && (refresh === 'force' || (refresh === 'stale' && previewPricesFetchedAt === null))) {
    previewPricesFetchedAt = Math.floor(Date.now() / 1000);
  }
  const roles: [string, string][] = [
    ['planner', record.config.planning.default_model],
    ['implement', record.config.planning.default_execution_model],
    ['qa', record.config.planning.default_execution_model],
  ];
  const loaded = online && previewPricesFetchedAt !== null;
  const usedModels = new Set(roles.map(([, model]) => model));
  return {
    status: {
      enabled,
      source: cfg.source,
      url: cfg.url ?? null,
      refresh_hours: cfg.refresh_hours,
      fetched_at: online ? previewPricesFetchedAt : null,
      stale: false,
      loaded,
      models: loaded ? 15 : 0,
      overrides: previewOverrides.size,
      note:
        cfg.source === 'aws'
          ? "Couldn't read AWS prices; using estimates. You can type a price for any model below."
          : cfg.source === 'none'
            ? 'no price source (`prism pricing source models.dev` turns prices on)'
            : null,
    },
    rows: enabled
      ? roles.map(([role, model]) => {
          const typed = previewOverrides.get(model);
          const found = typed ? { provider: 'custom', price: typed } : loaded ? previewPrice(model) : null;
          return {
            role,
            harness: record.config.harness.active,
            model,
            provider: found?.provider ?? null,
            price: found?.price ?? null,
            origin: found ? (typed ? ('override' as const) : ('source' as const)) : null,
          };
        })
      : [],
    other_overrides: enabled
      ? [...previewOverrides]
          .filter(([model]) => !usedModels.has(model))
          .map(([model, price]) => ({
            role: '',
            harness: '',
            model,
            provider: 'custom',
            price,
            origin: 'override' as const,
          }))
      : [],
  };
}

/** The price source, when it was fetched, and the prices of this project's roles. */
export async function getPricing(
  refresh: 'cache' | 'stale' | 'force',
  workspaceRoot?: string,
): Promise<PricingView> {
  if (isTauriRuntime()) {
    return invoke<PricingView>('get_pricing', { refresh, workspaceRoot: workspaceRoot ?? null });
  }
  return browserPricingView(getBrowserWorkspace(workspaceRoot), refresh);
}

/** A price a person typed for a model (USD per million tokens); `null` removes it. */
export async function setPriceOverride(
  harness: string,
  model: string,
  price: { input: number; output: number; cache_read?: number; cache_write?: number } | null,
  workspaceRoot?: string,
): Promise<PricingView> {
  if (isTauriRuntime()) {
    return invoke<PricingView>('set_price_override', {
      harness,
      model,
      input: price?.input ?? null,
      output: price?.output ?? null,
      cacheRead: price?.cache_read ?? null,
      cacheWrite: price?.cache_write ?? null,
      clear: price === null,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  const id = model.trim();
  if (!id) throw new Error('Enter a model id.');
  if (price === null) {
    previewOverrides.delete(id);
  } else {
    for (const [name, v] of [['Input', price.input], ['Output', price.output], ['Cache read', price.cache_read ?? 0], ['Cache write', price.cache_write ?? 0]] as const) {
      if (!Number.isFinite(v) || v < 0) throw new Error(`${name} price must be a number, zero or more.`);
    }
    previewOverrides.set(id, { input: price.input, output: price.output, cache_read: price.cache_read ?? 0, cache_write: price.cache_write ?? 0 });
  }
  return browserPricingView(getBrowserWorkspace(workspaceRoot), 'cache');
}

/** A person chooses where prices come from. */
export async function setPricingSource(
  source: PricingSource,
  url: string | null,
  workspaceRoot?: string,
): Promise<PricingView> {
  if (isTauriRuntime()) {
    return invoke<PricingView>('set_pricing_source', { source, url, workspaceRoot: workspaceRoot ?? null });
  }
  if (source === 'url' && !(url ?? '').trim()) {
    throw new Error('A custom source needs a URL.');
  }
  const record = getBrowserWorkspace(workspaceRoot);
  record.config = {
    ...record.config,
    pricing: { source, url: source === 'url' ? (url ?? '').trim() : null, refresh_hours: record.config.pricing?.refresh_hours ?? 24 },
  };
  return browserPricingView(record, 'stale');
}

/** What the rest of the plan should cost, for the cost panel (null with cost tracking off). */
export async function getCostProjection(workspaceRoot?: string): Promise<CostProjection | null> {
  if (isTauriRuntime()) {
    return invoke<CostProjection | null>('get_cost_projection', { workspaceRoot: workspaceRoot ?? null });
  }
  const record = getBrowserWorkspace(workspaceRoot);
  if (record.config.budget?.enabled === false) return null;
  const spent =
    Object.values(record.run_state.usage_by_model ?? {}).reduce((sum, u) => sum + u.cost_micro_usd, 0) / 1e6;
  const remaining = record.dag.tickets.filter((t) => t.status !== 'verified' && t.status !== 'superseded');
  const usd = Math.round((remaining.length * 0.34 + 0.9) * 100) / 100;
  return {
    spent_usd: Math.round(spent * 100) / 100,
    remaining_usd: usd,
    projected_total_usd: Math.round((spent + usd) * 100) / 100,
    low_usd: Math.round((spent + usd * 0.7) * 100) / 100,
    high_usd: Math.round((spent + usd * 1.6) * 100) / 100,
    remaining_slices: remaining.length,
    source: 'defaults',
    price_basis: previewPricesFetchedAt !== null ? 'prices from models.dev: acceptance reviewer claude-sonnet-5-5 at 0.50x Opus' : null,
  };
}

// ---------------------------------------------------------------------------------------------
// Workflow templates
// ---------------------------------------------------------------------------------------------

const previewStep = (
  id: string,
  label: string,
  kind: WorkflowStep['kind'],
  failure: string,
  extra: Partial<WorkflowStep> = {},
): WorkflowStep => ({
  id,
  label,
  kind,
  role: kind === 'agent' ? id : null,
  milestone: false,
  repair: false,
  on_fail: null,
  max_rounds: null,
  on_exhausted: null,
  failure,
  ...extra,
});

/** Browser preview only: a few of the factory templates so Settings and the wizard can be tried. */
const PREVIEW_WORKFLOWS: WorkflowSummary[] = [
  {
    id: 'prism-e2e',
    name: 'PRISM end-to-end',
    description: previewMarkdownOn()
      ? FIXTURE_PLACE
      : 'Implement the ticket with end-to-end tests, gate it with QA, then check the whole milestone end to end.',
    best_for: 'Most projects: thin tickets proven through the real user-facing surface.',
    source_title: 'PRISM default flow',
    source_url: '',
    attribution_note: "PRISM's own default flow. Nothing is taken from an outside source.",
    origin: 'factory',
    status: 'factory',
    steps: [
      previewStep('implement', 'Implement + E2E tests', 'agent', 'On failure: the planner is asked'),
      previewStep('perform_qa', 'QA (E2E coverage + red-team)', 'agent', 'On failure: back to Implement + E2E tests; after 3 failed round(s): the planner re-scopes the ticket', { on_fail: 'Implement + E2E tests', max_rounds: 3, on_exhausted: 'planner' }),
      previewStep('vision_e2e', 'Milestone E2E & Stable release', 'agent', 'On failure: fix tickets are added', { milestone: true }),
    ],
    parameters: [],
    readme: '',
  },
  {
    id: 'prism-tdd',
    name: 'PRISM test-first',
    description:
      'A test author writes failing tests first, the implementer turns them green, QA gates, the milestone is checked end to end.',
    best_for: 'Libraries and logic-heavy code where the contract can be written down as tests first.',
    source_title: 'PRISM test-first flow',
    source_url: '',
    attribution_note: "PRISM's own test-first flow. Nothing is taken from an outside source.",
    origin: 'factory',
    status: 'factory',
    steps: [
      previewStep('make_it_red', 'Make it red (TDD)', 'agent', 'On failure: the planner is asked'),
      previewStep('make_it_green', 'Make it green', 'agent', 'On failure: back to Make it red (TDD)', { on_fail: 'Make it red (TDD)' }),
      previewStep('perform_qa', 'Perform QA', 'agent', 'On failure: back to Make it green', { on_fail: 'Make it green' }),
      previewStep('vision_e2e', 'Vision E2E & Stable release', 'agent', 'On failure: fix tickets are added', { milestone: true }),
    ],
    parameters: [],
    readme: '',
  },
  {
    id: 'stripe-minions',
    name: 'Stripe Minions (one-shot, then CI)',
    description:
      'One agent run per ticket, then deterministic lint and CI with at most two repair rounds, then a person reviews.',
    best_for: 'Teams with fast linters and a reliable CI, where most tickets should land from a single agent run.',
    source_title: "Minions: Stripe's one-shot, end-to-end coding agents (parts 1 and 2)",
    source_url: 'https://stripe.dev/blog/minions-stripes-one-shot-end-to-end-coding-agents',
    attribution_note:
      'Taken from the source: one agent run, then deterministic lint and CI, a CI repair agent, at most two CI rounds, a person reviews. Adapted for PRISM: lint and CI are local commands; the human review is an approval gate.',
    origin: 'factory',
    status: 'factory',
    steps: [
      previewStep('implement', 'Implement (one shot)', 'agent', 'On failure: the planner is asked'),
      previewStep('lint', 'Lint', 'commands', 'On failure: back to Implement (one shot)', { on_fail: 'Implement (one shot)' }),
      previewStep('ci', 'CI', 'commands', 'On failure: back to Fix CI; after 2 failed round(s): a person decides', { on_fail: 'Fix CI', max_rounds: 2, on_exhausted: 'human' }),
      previewStep('fix_ci', 'Fix CI', 'agent', 'Repair step: runs only when CI fails, then back to CI', { repair: true }),
      previewStep('review', 'Human review', 'human_gate', 'Rejected: back to Implement (one shot)', { on_fail: 'Implement (one shot)' }),
    ],
    parameters: [
      { name: 'lint_commands', kind: 'commands', description: 'Fast deterministic checks run right after the agent.', optional: false, default: [] },
      { name: 'ci_commands', kind: 'commands', description: 'What stands in for CI.', optional: false, default: [] },
    ],
    readme: '',
  },
  {
    id: 'spec-driven',
    name: 'Spec-driven (Spec Kit)',
    description:
      'Plan the ticket from the spec, a person approves the plan, implement, check the code against the spec, then QA.',
    best_for: 'Work where getting the requirements right matters more than speed.',
    source_title: 'GitHub Spec Kit',
    source_url: 'https://github.com/github/spec-kit',
    attribution_note:
      'Taken from the source: the spec is the source of truth, a plan is reviewed before implementation, the result is checked against the spec. Adapted for PRISM: the plan is written per slice so the gate has something to approve.',
    origin: 'factory',
    status: 'factory',
    steps: [
      previewStep('plan', 'Plan the slice', 'agent', 'On failure: the planner is asked'),
      previewStep('approve_plan', 'Approve the plan', 'human_gate', 'Rejected: back to Plan the slice', { on_fail: 'Plan the slice' }),
      previewStep('implement', 'Implement the plan', 'agent', 'On failure: back to Plan the slice'),
      previewStep('converge', 'Check code against spec', 'agent', 'On failure: back to Implement the plan; after 3 failed round(s): the planner re-scopes the ticket', { on_fail: 'Implement the plan', max_rounds: 3, on_exhausted: 'planner' }),
      previewStep('perform_qa', 'QA', 'agent', 'On failure: back to Implement the plan', { on_fail: 'Implement the plan' }),
    ],
    parameters: [
      { name: 'gate_commands', kind: 'commands', description: 'Commands QA must see pass.', optional: true, default: [] },
    ],
    readme: '',
  },
];
const previewUserWorkflows: WorkflowSummary[] = [];
const previewWorkflowState = { applied: 'prism-e2e' as string | null };

function previewWorkflowRunActive(workspaceRoot?: string): boolean {
  try {
    return getBrowserWorkspace(workspaceRoot).run_state.status === 'running';
  } catch {
    return false;
  }
}

/** Browser preview: the add-ons of the `packs` scenario (sv is new until approved). */
const previewAddons: Addon[] = [
  {
    id: 'sv',
    version: '0.1.0',
    dir: '~/.local/share/prism/packs/sv',
    source: 'user',
    signed: true,
    trust: 'new',
    on: false,
  },
  {
    id: 'lint-kit',
    version: '1.2.0',
    dir: '.prism/packs/lint-kit',
    source: 'project',
    signed: false,
    trust: 'approved',
    on: true,
  },
];

/** Add-on packs installed for the project (none: the list is empty and the UI says nothing). */
export async function listAddons(workspaceRoot?: string): Promise<Addon[]> {
  if (isTauriRuntime()) {
    return invoke<Addon[]>('list_addons', { workspaceRoot: workspaceRoot ?? null });
  }
  return previewScenario() === 'packs' ? previewAddons.map((a) => ({ ...a })) : [];
}

/** The Approve button: pins the add-on as it is now. */
export async function approveAddon(id: string, workspaceRoot?: string): Promise<Addon> {
  if (isTauriRuntime()) {
    return invoke<Addon>('approve_addon', { id, workspaceRoot: workspaceRoot ?? null });
  }
  const addon = previewAddons.find((a) => a.id === id);
  if (!addon) throw new Error(`No add-on ${id} is installed.`);
  addon.trust = 'approved';
  addon.on = true;
  const record = browserWorkspaces.get(primaryWorkspaceRoot);
  if (record?.run_state.pack_alerts) delete record.run_state.pack_alerts[id];
  return { ...addon };
}

/** The brief of the gate a ticket waits at (null: an ordinary gate). */
export async function getGateBrief(ticketId: string, workspaceRoot?: string): Promise<GateBrief | null> {
  if (isTauriRuntime()) {
    return invoke<GateBrief | null>('get_gate_brief', { ticketId, workspaceRoot: workspaceRoot ?? null });
  }
  return previewScenario() === 'packs' && ticketId === 'T03'
    ? {
        text: '## Brief for T03\n\n- The block passes its simulation.\n- Coverage is 96%.\n',
      }
    : null;
}

/** The evidence a ticket's flow requires (empty: the flow declares none). */
export async function getTicketEvidence(ticketId: string, workspaceRoot?: string): Promise<EvidenceRow[]> {
  if (isTauriRuntime()) {
    return invoke<EvidenceRow[]>('get_ticket_evidence', { ticketId, workspaceRoot: workspaceRoot ?? null });
  }
  return previewScenario() === 'packs' && ticketId === 'T03'
    ? [
        { name: 'Coverage', path: '.prism/evidence/T03/coverage.txt', status: 'present' },
        { name: 'Waveform', path: '.prism/evidence/T03/wave.txt', status: 'missing' },
      ]
    : [];
}

/** Every workflow template, which one the project uses, and whether a run blocks changes. */
export async function listWorkflows(workspaceRoot?: string): Promise<WorkflowListing> {
  if (isTauriRuntime()) {
    return invoke<WorkflowListing>('list_workflows', { workspaceRoot: workspaceRoot ?? null });
  }
  return {
    workflows: [...previewUserWorkflows, ...PREVIEW_WORKFLOWS].map((w) => structuredClone(w)),
    applied: previewWorkflowState.applied,
    run_active: previewWorkflowRunActive(workspaceRoot),
    default_id: 'prism-e2e',
  };
}

export async function applyWorkflow(
  id: string,
  params: Record<string, string[]> = {},
  workspaceRoot?: string,
): Promise<WorkflowApplyReport> {
  if (isTauriRuntime()) {
    return invoke<WorkflowApplyReport>('apply_workflow', {
      id,
      params,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (previewWorkflowRunActive(workspaceRoot)) {
    throw new Error('A run is active; stop it before changing the workflow.');
  }
  const found = [...previewUserWorkflows, ...PREVIEW_WORKFLOWS].find((w) => w.id === id);
  if (!found) throw new Error(`no workflow \`${id}\``);
  previewWorkflowState.applied = id;
  return {
    id,
    backup: '.prism/workflows/backup-preview.toml',
    agents_written: [],
    agents_kept: [],
    states: found.steps.map((s) => s.id),
    values: params,
  };
}

/** Save the project's current flow as a template; returns its id. */
export async function saveWorkflow(
  name: string,
  description: string,
  inWorkspace: boolean,
  workspaceRoot?: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>('save_workflow', {
      name,
      description,
      inWorkspace,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (!name.trim()) throw new Error('A template needs a name.');
  const id = name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  const current = [...previewUserWorkflows, ...PREVIEW_WORKFLOWS].find(
    (w) => w.id === previewWorkflowState.applied,
  );
  if ([...previewUserWorkflows, ...PREVIEW_WORKFLOWS].some((w) => w.id === id && w.origin !== 'factory')) {
    throw new Error(`${id} already exists; choose another name.`);
  }
  previewUserWorkflows.push({
    ...structuredClone(current ?? PREVIEW_WORKFLOWS[0]),
    id,
    name: name.trim(),
    description: description.trim() || `Saved from the current flow.`,
    source_title: 'Saved from a PRISM workspace',
    source_url: '',
    origin: inWorkspace ? 'workspace' : 'user',
    status: inWorkspace ? 'custom' : 'user',
  });
  return id;
}

export async function exportWorkflow(
  id: string,
  dest: string,
  workspaceRoot?: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>('export_workflow', { id, dest, workspaceRoot: workspaceRoot ?? null });
  }
  return dest.trim() || `~/Downloads/${id}.zip`;
}

export async function importWorkflow(
  path: string,
  inWorkspace: boolean,
  workspaceRoot?: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>('import_workflow', {
      path,
      inWorkspace,
      workspaceRoot: workspaceRoot ?? null,
    });
  }
  if (!path.trim()) throw new Error('Enter the path of a template folder or .zip file.');
  const id = 'imported-flow';
  if (previewUserWorkflows.some((w) => w.id === id)) {
    throw new Error(`${id} already exists; remove it first.`);
  }
  previewUserWorkflows.push({
    ...structuredClone(PREVIEW_WORKFLOWS[2]),
    id,
    name: 'Imported flow',
    origin: inWorkspace ? 'workspace' : 'user',
    status: inWorkspace ? 'custom' : 'user',
  });
  return id;
}
