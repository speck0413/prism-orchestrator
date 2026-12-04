// Which Settings sections have unsaved changes: the draft against what was last saved, key by key.
import type { PrismConfig } from '../../types/prism';
import type { SettingsSectionId } from './settingsSections';
import { DEFAULT_RUNNER, DEFAULT_TOOLS } from '../AutomationSettingsSection';

const differs = (a: unknown, b: unknown) => JSON.stringify(a ?? null) !== JSON.stringify(b ?? null);

const without = <T extends object>(value: T | null | undefined, keys: string[]): Record<string, unknown> => {
  const out: Record<string, unknown> = { ...(value ?? {}) };
  for (const k of keys) delete out[k];
  return out;
};
const pick = (value: object | null | undefined, keys: string[]): Record<string, unknown> => {
  const src = (value ?? {}) as Record<string, unknown>;
  return Object.fromEntries(keys.map((k) => [k, src[k] ?? null]));
};

/** The configuration with every field that has a default written out, so "not set" and "set to the default" are the same. */
export function normalizeConfig(cfg: PrismConfig): PrismConfig {
  return {
    ...cfg,
    harness: { ...cfg.harness, claude_lean: cfg.harness.claude_lean ?? true, claude_tools: cfg.harness.claude_tools ?? DEFAULT_TOOLS },
    runner: { ...DEFAULT_RUNNER, ...(cfg.runner ?? {}), max_run_usd: cfg.runner?.max_run_usd ?? null, max_budget_usd_per_dispatch: cfg.runner?.max_budget_usd_per_dispatch ?? null },
    budget: { enabled: cfg.budget?.enabled !== false },
    pricing: { source: cfg.pricing?.source ?? 'models.dev', url: cfg.pricing?.url ?? null, refresh_hours: cfg.pricing?.refresh_hours ?? 24 },
    permissions: {
      mode: cfg.permissions?.mode ?? 'project_commands',
      reviewers: cfg.permissions?.reviewers ?? 'allow_everything',
      allowed_commands: cfg.permissions?.allowed_commands ?? [],
    },
    nav: { enabled: cfg.nav?.enabled !== false, provider: cfg.nav?.provider?.trim() || null, answer_tokens: cfg.nav?.answer_tokens ?? null, rg_path: cfg.nav?.rg_path?.trim() || null, ctags_path: cfg.nav?.ctags_path?.trim() || null },
    design: { system: cfg.design?.system ?? 'prism', phone: cfg.design?.phone !== false },
    planning: { ...cfg.planning, test_strategy: cfg.planning.test_strategy ?? 'e2e_only', spec_path: cfg.planning.spec_path ?? 'docs/PRD.md' },
  };
}

/** Whether two configurations differ in anything a person could have changed. */
export function configChanged(a: PrismConfig, b: PrismConfig): boolean {
  return differs(normalizeConfig(a), normalizeConfig(b));
}

const HARNESS_ELSEWHERE = ['skills', 'mcp_servers', 'claude_tools', 'claude_lean'];
const RUNNER_SPENDING = ['max_run_usd', 'max_budget_usd_per_dispatch'];

/** The sections whose fields differ between `draft` and `saved`; `window` / `agentFiles` are the page's own drafts. */
export function dirtySections(
  draft: PrismConfig,
  saved: PrismConfig,
  extra: { window: boolean; agentFiles: boolean },
): Set<SettingsSectionId> {
  draft = normalizeConfig(draft);
  saved = normalizeConfig(saved);
  const out = new Set<SettingsSectionId>();
  const mark = (id: SettingsSectionId, changed: boolean) => {
    if (changed) out.add(id);
  };
  mark(
    'ai',
    differs(without(draft.harness, HARNESS_ELSEWHERE), without(saved.harness, HARNESS_ELSEWHERE)) ||
      differs(draft.harnesses, saved.harnesses) ||
      differs(draft.nav, saved.nav) ||
      differs(draft.roles, saved.roles) ||
      differs(draft.fallbacks, saved.fallbacks) ||
      differs(draft.planning?.default_model, saved.planning?.default_model) ||
      differs(draft.planning?.default_execution_model, saved.planning?.default_execution_model) ||
      differs(draft.models?.endpoints, saved.models?.endpoints),
  );
  mark(
    'spending',
    differs(pick(draft.runner, RUNNER_SPENDING), pick(saved.runner, RUNNER_SPENDING)) ||
      differs(draft.budget, saved.budget) ||
      differs(draft.pricing, saved.pricing),
  );
  mark(
    'permissions',
    differs(draft.permissions, saved.permissions) || differs(draft.harness.claude_tools, saved.harness.claude_tools),
  );
  mark(
    'flow',
    differs(draft.design, saved.design) ||
      differs(without(draft.runner, RUNNER_SPENDING), without(saved.runner, RUNNER_SPENDING)) ||
      differs(draft.harness.claude_lean, saved.harness.claude_lean) ||
      differs(
        without(draft.planning, ['default_model', 'default_execution_model']),
        without(saved.planning, ['default_model', 'default_execution_model']),
      ),
  );
  mark('window', extra.window);
  mark(
    'advanced',
    extra.agentFiles ||
      differs(without(draft.models, ['endpoints']), without(saved.models, ['endpoints'])) ||
      differs(draft.context_limits, saved.context_limits) ||
      differs(draft.state_machines, saved.state_machines) ||
      differs(draft.standup_review, saved.standup_review) ||
      differs(draft.harness.skills, saved.harness.skills) ||
      differs(draft.harness.mcp_servers, saved.harness.mcp_servers) ||
      differs(draft.git, saved.git) ||
      differs(draft.ui, saved.ui),
  );
  return out;
}
