import { expect, test } from '@playwright/test';
import {
  applyRows,
  effectiveRow,
  readRow,
  readRows,
  setRowFallback,
  setRowModel,
} from '../ui/src/components/settings/rolesModel';
import type { PrismConfig } from '../ui/src/types/prism';

// "Who does what" keeps one decision in several config keys. These tests pin down which keys a
// row owns: reading, writing and reading again agree, and old configs read the way the runner
// reads them (no browser needed).

function baseConfig(): PrismConfig {
  return {
    harness: { active: 'claude', binary_path: null, skills: [], mcp_servers: [] },
    planning: { default_model: 'claude-opus-5-5', default_execution_model: 'claude-haiku-5-5' },
    context_limits: { default: 100000 },
    git: {},
    ui: {},
    models: {
      allowed: [],
      denied: [],
      aliases: { planning: 'claude-opus-5-5', fast: 'claude-haiku-5-5', e2e_vision: 'claude-opus-5-5', balanced: 'claude-sonnet-5-5' },
      list_models_command: null,
      endpoints: {},
    },
    standup_review: null,
    state_machines: { planning: { policy: 'back_any_forward_one', states: [] }, implementation: { policy: 'back_any_forward_one', states: [] } },
  } as unknown as PrismConfig;
}

/** What `plan_gen::apply_project_setup` writes for a new project. */
function wizardConfig(): PrismConfig {
  const c = baseConfig();
  c.roles = {
    planner: { harness: 'claude', model: 'claude-opus-5-5' },
    implement: { harness: 'claude', model: 'claude-haiku-5-5' },
    qa: { harness: 'claude', model: 'claude-opus-5-5' },
    milestone_e2e: { harness: 'claude', model: 'claude-opus-5-5' },
  };
  return c;
}

test.describe('Who does what: the keys a row owns', () => {
  test('an old config with only the defaults reads as Planning, Building and nothing else', () => {
    const c = baseConfig();
    const rows = readRows(c);
    expect(rows.planning).toMatchObject({ model: 'claude-opus-5-5', harness: 'claude', fallback: null });
    expect(rows.building.model).toBe('claude-haiku-5-5');
    expect(rows.reviewing.model).toBe('');
    // The milestone check has no role yet but the alias names its model.
    expect(rows.milestone.model).toBe('claude-opus-5-5');
    expect(rows.highstakes.model).toBe('');
    // Empty rows follow another row.
    expect(effectiveRow(c, 'reviewing').model).toBe('claude-opus-5-5');
    expect(effectiveRow(c, 'highstakes').model).toBe('claude-opus-5-5');
  });

  test('a role entry wins over the default, an alias named as a model is read as the model it points at', () => {
    const c = baseConfig();
    c.roles = { planner: { model: 'planning' }, implement: { harness: 'opencode', model: 'qwen3-coder', fallback: 'none' } };
    expect(readRow(c, 'planning').model).toBe('claude-opus-5-5');
    expect(readRow(c, 'building')).toEqual({ model: 'qwen3-coder', harness: 'opencode', fallback: 'none' });
  });

  test('choosing the Planning model writes the default, the alias and the planner role together', () => {
    const next = setRowModel(wizardConfig(), 'planning', 'claude-sonnet-5-5', 'claude');
    expect(next.planning.default_model).toBe('claude-sonnet-5-5');
    expect(next.models?.aliases.planning).toBe('claude-sonnet-5-5');
    expect(next.roles?.planner).toEqual({ harness: 'claude', model: 'claude-sonnet-5-5' });
    // The other rows are untouched.
    expect(next.roles?.qa).toEqual({ harness: 'claude', model: 'claude-opus-5-5' });
    expect(next.planning.default_execution_model).toBe('claude-haiku-5-5');
  });

  test('choosing the Building model writes default_execution_model, alias fast and roles.implement, and test_author when it exists', () => {
    const c = wizardConfig();
    c.roles!.test_author = { harness: 'claude', model: 'claude-haiku-5-5' };
    const next = setRowModel(c, 'building', 'claude-sonnet-5-5', 'claude');
    expect(next.planning.default_execution_model).toBe('claude-sonnet-5-5');
    expect(next.models?.aliases.fast).toBe('claude-sonnet-5-5');
    expect(next.roles?.implement?.model).toBe('claude-sonnet-5-5');
    expect(next.roles?.test_author?.model).toBe('claude-sonnet-5-5');
    // Without a test author role none is created.
    expect(setRowModel(wizardConfig(), 'building', 'claude-sonnet-5-5', 'claude').roles?.test_author).toBeUndefined();
  });

  test('the milestone check owns alias e2e_vision and roles.milestone_e2e; Reviewing owns roles.qa; High-stakes owns its role only', () => {
    let c = setRowModel(wizardConfig(), 'milestone', 'claude-sonnet-5-5', 'claude');
    expect(c.models?.aliases.e2e_vision).toBe('claude-sonnet-5-5');
    expect(c.roles?.milestone_e2e?.model).toBe('claude-sonnet-5-5');
    c = setRowModel(c, 'reviewing', 'claude-haiku-5-5', 'claude');
    expect(c.roles?.qa?.model).toBe('claude-haiku-5-5');
    c = setRowModel(c, 'highstakes', 'claude-opus-5-5', 'claude');
    expect(c.roles?.high_stakes_review).toEqual({ model: 'claude-opus-5-5' });
    expect(Object.keys(c.models!.aliases).sort()).toEqual(['balanced', 'e2e_vision', 'fast', 'planning']);
  });

  test('giving a row back clears its keys; the row then follows the one above it', () => {
    let c = setRowModel(wizardConfig(), 'milestone', '', '');
    expect(c.models?.aliases.e2e_vision).toBeUndefined();
    expect(c.roles?.milestone_e2e).toBeUndefined();
    expect(readRow(c, 'milestone').model).toBe('');
    c = setRowModel(c, 'reviewing', '', '');
    expect(c.roles?.qa).toBeUndefined();
    // A fallback keeps the role entry alive but without a model.
    c = setRowFallback(setRowModel(wizardConfig(), 'reviewing', 'x-model', 'claude'), 'reviewing', 'none');
    c = setRowModel(c, 'reviewing', '', '');
    expect(c.roles?.qa).toEqual({ fallback: 'none' });
  });

  test('a model from another tool names that tool; the project tool is only written when the role already named one', () => {
    const c = baseConfig();
    const other = setRowModel(c, 'building', 'qwen3-coder', 'opencode');
    expect(other.roles?.implement).toEqual({ harness: 'opencode', model: 'qwen3-coder' });
    // Back to the project's tool: a role that never named a tool still does not.
    const back = setRowModel(c, 'reviewing', 'claude-haiku-5-5', 'claude');
    expect(back.roles?.qa).toEqual({ model: 'claude-haiku-5-5' });
    // ...but a role that had one keeps naming one.
    const kept = setRowModel(other, 'building', 'claude-haiku-5-5', 'claude');
    expect(kept.roles?.implement).toEqual({ harness: 'claude', model: 'claude-haiku-5-5' });
  });

  test('"When usage runs out": wait, switch to another model, or leave it to the fallback rules', () => {
    let c = setRowFallback(wizardConfig(), 'reviewing', 'none');
    expect(c.roles?.qa?.fallback).toBe('none');
    c = setRowFallback(c, 'reviewing', { harness: 'opencode', model: 'qwen3-coder' });
    expect(readRow(c, 'reviewing').fallback).toEqual({ harness: 'opencode', model: 'qwen3-coder' });
    c = setRowFallback(c, 'reviewing', null);
    expect(c.roles?.qa?.fallback).toBeUndefined();
    expect(c.roles?.qa?.model).toBe('claude-opus-5-5');
  });

  test('load, table, save, load: a configuration the wizard wrote comes back identical', () => {
    const c = wizardConfig();
    c.roles!.qa.fallback = 'none';
    c.roles!.high_stakes_review = { model: 'claude-opus-5-5', fallback: { harness: 'opencode', model: 'qwen3-coder' } };
    const saved = applyRows(c, readRows(c));
    expect(saved).toEqual(c);
    expect(readRows(saved)).toEqual(readRows(c));
  });

  test('load, table, save, load: an old configuration is tidied once, then stays as it is', () => {
    const old = baseConfig();
    old.roles = { planner: { model: 'planning' }, qa: { harness: 'claude', model: 'claude-sonnet-5-5', fallback: 'none' } };
    const once = applyRows(old, readRows(old));
    // The rows read the same before and after.
    expect(readRows(once)).toEqual(readRows(old));
    // The alias used as a model is now the model; the other keys are as they were.
    expect(once.roles?.planner?.model).toBe('claude-opus-5-5');
    expect(once.roles?.qa).toEqual({ harness: 'claude', model: 'claude-sonnet-5-5', fallback: 'none' });
    expect(once.models?.aliases.balanced).toBe('claude-sonnet-5-5');
    // Saving again changes nothing.
    expect(applyRows(once, readRows(once))).toEqual(once);
  });

  test('a config without [models] gets aliases only when a row owns one', () => {
    const c = baseConfig();
    c.models = null;
    const next = setRowModel(c, 'reviewing', 'claude-haiku-5-5', 'claude');
    expect(next.models).toBeNull();
    expect(setRowModel(c, 'building', 'claude-haiku-5-5', 'claude').models?.aliases.fast).toBe('claude-haiku-5-5');
  });
});

test.describe('Tool names and versions', () => {
  test('a version that repeats the tool name is shortened', async () => {
    const { toolVersionWords, harnessWords } = await import('../ui/src/utils/words');
    expect(toolVersionWords('2.1.4 (Claude Code)', { name: 'claude', display_name: 'Claude Code' })).toBe('2.1.4');
    expect(toolVersionWords('opencode 0.3.1', { name: 'opencode', display_name: 'OpenCode' })).toBe('0.3.1');
    expect(toolVersionWords('2.1.4', { name: 'claude', display_name: 'Claude Code' })).toBe('2.1.4');
    expect(toolVersionWords('Codex', { name: 'codex', display_name: 'Codex' })).toBe('Codex');
    expect(toolVersionWords(null, { name: 'pi' })).toBe('');
    expect(harnessWords('opencode')).toBe('OpenCode');
    expect(harnessWords('claude')).toBe('Claude Code');
  });
});
