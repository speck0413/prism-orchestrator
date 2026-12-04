// "Who does what": five rows, each one decision that the configuration keeps in several places.
// This module is the only place that knows which keys a row owns, so reading a row and writing
// it back agree (the audit found the same decision stored in four places that could drift apart).
//
//   row                 default key                      alias        role (`[roles.<role>]`)
//   Planning            planning.default_model           planning     planner
//   Building            planning.default_execution_model fast         implement (and test_author when it exists)
//   Reviewing           -                                -            qa
//   Milestone check     -                                e2e_vision   milestone_e2e
//   High-stakes review  -                                -            high_stakes_review
//
// A row with no model of its own follows another row (Reviewing and Milestone check follow
// Planning, High-stakes review follows the Milestone check, as the runner resolves it).
import type { FallbackTarget, PrismConfig, RoleConfig } from '../../types/prism';

export type RoleRowId = 'planning' | 'building' | 'reviewing' | 'milestone' | 'highstakes';

export interface RoleRowDef {
  id: RoleRowId;
  /** The `[roles.<role>]` key. */
  role: string;
  label: string;
  help: string;
  /** `[planning]` key kept in step, when the row has one. */
  defaultKey?: 'default_model' | 'default_execution_model';
  /** `[models.aliases]` key kept in step, when the row has one. */
  alias?: string;
  /** Another role that is kept in step when it is configured. */
  companionRole?: string;
  /** The row this one follows while it has no model of its own; null when it must have one. */
  follows: RoleRowId | null;
  /** Config keys shown in the row's tooltip. */
  keys: string;
}

export const ROLE_ROWS: RoleRowDef[] = [
  {
    id: 'planning',
    role: 'planner',
    label: 'Planning',
    help: 'Writes the plan and answers when a ticket is stuck',
    defaultKey: 'default_model',
    alias: 'planning',
    follows: null,
    keys: 'planning.default_model, models.aliases.planning, roles.planner',
  },
  {
    id: 'building',
    role: 'implement',
    label: 'Building',
    help: 'Writes tests and code',
    defaultKey: 'default_execution_model',
    alias: 'fast',
    companionRole: 'test_author',
    follows: null,
    keys: 'planning.default_execution_model, models.aliases.fast, roles.implement',
  },
  {
    id: 'reviewing',
    role: 'qa',
    label: 'Reviewing',
    help: 'Reads each change before it is merged',
    follows: 'planning',
    keys: 'roles.qa',
  },
  {
    id: 'milestone',
    role: 'milestone_e2e',
    label: 'Milestone check',
    help: 'Tries the app like a person at each milestone',
    alias: 'e2e_vision',
    follows: 'planning',
    keys: 'models.aliases.e2e_vision, roles.milestone_e2e',
  },
  {
    id: 'highstakes',
    role: 'high_stakes_review',
    label: 'High-stakes review',
    help: 'Final check before a release',
    follows: 'milestone',
    keys: 'roles.high_stakes_review',
  },
];

export const ROLE_ROW_IDS = ROLE_ROWS.map((r) => r.id);
/** The roles the table owns; any other role keeps its own row under "More fallback rules". */
export const TABLE_ROLES = new Set(ROLE_ROWS.map((r) => r.role));

export function rowDef(id: RoleRowId): RoleRowDef {
  return ROLE_ROWS.find((r) => r.id === id) as RoleRowDef;
}

/** What a row says: the model (empty = follows another row), the tool when it is not the project's, and what it does when usage runs out. */
export interface RoleRowValue {
  model: string;
  harness: string;
  fallback: FallbackTarget | null;
}

/** The alias resolved to the model it names (an alias never needs more than one step to a real id). */
export function resolveAlias(config: PrismConfig, name: string): string {
  const target = config.models?.aliases?.[name]?.trim();
  return target && target !== name ? target : name;
}

/** The row as the configuration has it today. A role's own model wins over the `[planning]` key, as the runner reads it. */
export function readRow(config: PrismConfig, id: RoleRowId): RoleRowValue {
  const def = rowDef(id);
  const role: RoleConfig = config.roles?.[def.role] ?? {};
  let model = (role.model ?? '').trim();
  if (!model && def.defaultKey) model = (config.planning[def.defaultKey] ?? '').trim();
  if (!model && def.alias) model = (config.models?.aliases?.[def.alias] ?? '').trim();
  return {
    model: model ? resolveAlias(config, model) : '',
    harness: (role.harness ?? '').trim() || config.harness.active,
    fallback: role.fallback ?? null,
  };
}

/** Every row, in table order. */
export function readRows(config: PrismConfig): Record<RoleRowId, RoleRowValue> {
  return Object.fromEntries(ROLE_ROWS.map((r) => [r.id, readRow(config, r.id)])) as Record<RoleRowId, RoleRowValue>;
}

/** What a row with no model of its own resolves to (the model shown greyed). */
export function effectiveRow(config: PrismConfig, id: RoleRowId): RoleRowValue {
  const own = readRow(config, id);
  if (own.model) return own;
  const follows = rowDef(id).follows;
  return follows ? { ...effectiveRow(config, follows), fallback: own.fallback } : own;
}

function cleanRole(role: RoleConfig): RoleConfig | null {
  const out: RoleConfig = {};
  if (role.harness) out.harness = role.harness;
  if (role.model) out.model = role.model;
  if (role.fallback !== undefined && role.fallback !== null) out.fallback = role.fallback;
  return Object.keys(out).length > 0 ? out : null;
}

function setRoleParts(roles: Record<string, RoleConfig>, key: string, patch: RoleConfig) {
  const merged = { ...(roles[key] ?? {}), ...patch };
  if (patch.model === null) delete merged.model;
  if (patch.harness === null) delete merged.harness;
  const cleaned = cleanRole(merged);
  if (cleaned) roles[key] = cleaned;
  else delete roles[key];
}

/**
 * Choose a model (and the tool that runs it) for a row; an empty model gives the row back to
 * whatever it follows. Writes every key the row owns together and returns a new config.
 */
export function setRowModel(config: PrismConfig, id: RoleRowId, model: string, harness: string): PrismConfig {
  const def = rowDef(id);
  const next: PrismConfig = structuredClone(config);
  const chosen = model.trim();
  const active = next.harness.active;
  const roles = { ...(next.roles ?? {}) };
  const aliases = { ...(next.models?.aliases ?? {}) };

  // The tool is written down only when it is not the project's, or when the role already named one.
  const roleHarness = (key: string): string | null => {
    const existing = roles[key]?.harness?.trim();
    const wanted = (harness || active).trim();
    return wanted !== active || existing ? wanted : null;
  };

  const rolesToWrite = [def.role, ...(def.companionRole && roles[def.companionRole] ? [def.companionRole] : [])];
  for (const key of rolesToWrite) {
    if (chosen) setRoleParts(roles, key, { model: chosen, harness: roleHarness(key) });
    else setRoleParts(roles, key, { model: null, harness: null });
  }

  if (def.defaultKey && chosen) next.planning[def.defaultKey] = chosen;
  if (def.alias) {
    // An alias never points at itself ("planning" -> "planning").
    if (chosen && chosen !== def.alias) aliases[def.alias] = chosen;
    else delete aliases[def.alias];
  }

  next.roles = roles;
  if (next.models || Object.keys(aliases).length > 0) {
    next.models = { ...(next.models ?? { allowed: [], denied: [], aliases: {}, list_models_command: null, endpoints: {} }), aliases };
  }
  return next;
}

/** What a row does when usage runs out: wait, switch to a pair, or leave it to the fallback rules. */
export function setRowFallback(config: PrismConfig, id: RoleRowId, fallback: FallbackTarget | null): PrismConfig {
  const def = rowDef(id);
  const next: PrismConfig = structuredClone(config);
  const roles = { ...(next.roles ?? {}) };
  setRoleParts(roles, def.role, { fallback: fallback ?? undefined });
  next.roles = roles;
  return next;
}

/** Write every row's own value into the configuration (what saving the table does). */
export function applyRows(config: PrismConfig, rows: Record<RoleRowId, RoleRowValue>): PrismConfig {
  let next = config;
  for (const def of ROLE_ROWS) {
    const row = rows[def.id];
    next = setRowModel(next, def.id, row.model, row.model ? row.harness : '');
    next = setRowFallback(next, def.id, row.fallback);
  }
  return next;
}

/** The words the roles table uses for a `[roles.<role>]` key (the price table and the usage panel say the same). */
export function roleLabel(role: string): string {
  const row = ROLE_ROWS.find((r) => r.role === role || r.companionRole === role);
  if (row) return row.label;
  if (role === 'acceptance') return 'High-stakes review';
  if (role === 'other') return 'Other';
  return role;
}
