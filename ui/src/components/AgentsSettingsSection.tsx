import React from 'react';
import { Box, Button, Typography } from '@mui/material';
import { ModelPicker } from './models/ModelPicker';
import { TABLE_ROLES } from './settings/rolesModel';
import type { FacetTokens } from '../theme/facetTheme';
import type {
  AgentPair,
  FallbackRule,
  FallbackTarget,
  PrismConfig,
  RoleConfig,
  StateDefinition,
} from '../types/prism';

interface AgentsSettingsSectionProps {
  tokens: FacetTokens;
  workspaceRoot?: string;
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
  sectionSx: object;
}

export const HARNESSES = ['claude', 'opencode', 'antigravity', 'codex', 'pi', 'custom'];

const LEGACY_ROLE_BY_ID: Record<string, string> = {
  make_it_red: 'test_author',
  make_it_green: 'implement',
  perform_qa: 'qa',
  vision_e2e: 'milestone_e2e',
};

const ROLE_LABELS: Record<string, string> = {
  planner: 'Planning',
  implement: 'Building',
  test_author: 'Writing tests first',
  qa: 'Reviewing (QA)',
  milestone_e2e: 'Milestone check',
  high_stakes_review: 'High-stakes review (integration slices, milestones)',
};

/** The role a state plays: its `role`, else the one its legacy ID implies. */
export function roleOfState(state: StateDefinition): string | null {
  return state.role ?? LEGACY_ROLE_BY_ID[state.id] ?? null;
}

/** Roles the settings list: the planner, every role a step of the flow has, and any configured. */
export function listRoles(config: PrismConfig): string[] {
  // `high_stakes_review` is always listed: it is optional and has no step of its own.
  const roles = new Set<string>(['planner', 'high_stakes_review']);
  for (const state of config.state_machines.implementation.states) {
    const kind = state.kind ?? (state.agent_spec ? 'agent' : 'human_gate');
    const role = roleOfState(state);
    if (role && kind === 'agent') roles.add(role);
  }
  for (const role of Object.keys(config.roles ?? {})) roles.add(role);
  return [...roles];
}

type FallbackMode = 'table' | 'wait' | 'pair';

function modeOf(target: FallbackTarget | null | undefined): FallbackMode {
  if (target === 'none') return 'wait';
  return target ? 'pair' : 'table';
}

/**
 * Settings: which harness + model runs each role, what a role uses when that runs out
 * (`[roles]`), and the by-model fallback table (`[[fallbacks]]`). "Wait" is an option at both
 * levels.
 */
export const AgentsSettingsSection: React.FC<AgentsSettingsSectionProps> = ({
  tokens,
  workspaceRoot,
  draft,
  setDraft,
  sectionSx,
}) => {
  const [open, setOpen] = React.useState(false);
  // The five kinds of work in "Who does what" have their own rows there; any other role is listed here.
  const roles = listRoles(draft).filter((role) => !TABLE_ROLES.has(role));
  const fallbacks: FallbackRule[] = draft.fallbacks ?? [];
  const active = draft.harness.active;

  const setRole = (role: string, patch: Partial<RoleConfig>) =>
    setDraft((prev) => {
      const next: RoleConfig = { ...(prev.roles?.[role] ?? {}), ...patch };
      const rolesNext = { ...(prev.roles ?? {}) };
      const empty = !next.harness && !next.model && (next.fallback ?? null) === null;
      if (empty) delete rolesNext[role];
      else rolesNext[role] = next;
      return { ...prev, roles: rolesNext };
    });
  const setFallbacks = (update: (rows: FallbackRule[]) => FallbackRule[]) =>
    setDraft((prev) => ({ ...prev, fallbacks: update(prev.fallbacks ?? []) }));

  const helpSx = { fontSize: '12px', color: tokens.textMuted };
  const selectStyle: React.CSSProperties = {
    height: 28,
    fontSize: 12,
    backgroundColor: tokens.contentBg,
    color: tokens.textPrimary,
    border: `1px solid ${tokens.border}`,
    borderRadius: 3,
    padding: '0 6px',
    width: '100%',
  };

  const harnessSelect = (
    testId: string,
    value: string,
    onChange: (value: string) => void,
    emptyLabel?: string,
  ) => (
    <select
      className="prism-select"
      aria-label="AI coding tool"
      data-testid={testId}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      style={selectStyle}
    >
      {emptyLabel !== undefined && <option value="">{emptyLabel}</option>}
      {HARNESSES.map((h) => (
        <option key={h} value={h}>
          {h}
        </option>
      ))}
      {value && !HARNESSES.includes(value) && <option value={value}>{value}</option>}
    </select>
  );

  const pairEditor = (
    testId: string,
    pair: AgentPair,
    onChange: (pair: AgentPair) => void,
  ) => (
    <Box sx={{ display: 'grid', gridTemplateColumns: '130px 1fr', gap: 1 }}>
      {harnessSelect(`${testId}-harness`, pair.harness, (harness) => onChange({ ...pair, harness }))}
      <ModelPicker
        testId={`${testId}-model`}
        label="Model"
        value={pair.model}
        harness={pair.harness}
        defaultHarness={pair.harness || active}
        workspaceRoot={workspaceRoot}
        compact
        minWidth={120}
        onChange={(choice) => onChange({ harness: choice.harness || pair.harness, model: choice.model })}
      />
    </Box>
  );

  const columns = '150px 130px 1fr 190px 1.4fr';

  return (
    <Box sx={sectionSx} data-testid="settings-section-agents">
      <Box sx={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 1 }}>
        <Box>
          <Typography variant="subtitle1" component="h3">
            More fallback rules
          </Typography>
          <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
            When one tool and model run out, switch to another, for anything that is not one of the
            rows above.
          </Typography>
        </Box>
        <Button
          size="small"
          variant="outlined"
          data-testid="settings-more-fallbacks-toggle"
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          {open ? 'Hide' : 'Show'}
        </Button>
      </Box>
      {open && (
        <>
      {roles.length > 0 && (
        <>
          <Typography sx={helpSx} title="roles">Other kinds of work</Typography>
      <Box sx={{ display: 'grid', gridTemplateColumns: columns, gap: 1, alignItems: 'center' }}>
        {['Kind of work', 'Tool', 'Model', 'If this runs out, use…', ''].map((h) => (
          <Typography key={h} sx={{ fontSize: '12px', color: tokens.textMuted }}>
            {h}
          </Typography>
        ))}
        {roles.map((role) => {
          const cfg: RoleConfig = draft.roles?.[role] ?? {};
          const mode = modeOf(cfg.fallback);
          return (
            <React.Fragment key={role}>
              <Typography
                data-testid={`settings-role-${role}`}
                sx={{ fontSize: '12px', fontWeight: 600 }}
              >
                <span title={`roles.${role}`}>{ROLE_LABELS[role] ?? role}</span>
              </Typography>
              {harnessSelect(
                `settings-role-harness-${role}`,
                cfg.harness ?? '',
                (harness) => setRole(role, { harness: harness || null }),
                `default (${active})`,
              )}
              <ModelPicker
                testId={`settings-role-model-${role}`}
                label={`Model for ${ROLE_LABELS[role] ?? role}`}
                value={cfg.model ?? ''}
                harness={cfg.harness ?? active}
                defaultHarness={active}
                workspaceRoot={workspaceRoot}
                compact
                inherit={{
                  what: 'the project default',
                  model:
                    role === 'planner'
                      ? draft.planning.default_model
                      : draft.planning.default_execution_model,
                  harness: active,
                }}
                onChange={(choice) => {
                  const current = cfg.harness || active;
                  const harness =
                    choice.model && choice.harness && choice.harness !== current
                      ? choice.harness === active
                        ? null
                        : choice.harness
                      : (cfg.harness ?? null);
                  setRole(role, { model: choice.model || null, harness });
                }}
              />
              <select
                className="prism-select"
                aria-label={`When usage runs out: ${role}`}
                data-testid={`settings-role-fallback-${role}`}
                value={mode}
                onChange={(e) => {
                  const next = e.target.value as FallbackMode;
                  setRole(role, {
                    fallback:
                      next === 'table'
                        ? null
                        : next === 'wait'
                          ? 'none'
                          : { harness: 'opencode', model: '' },
                  });
                }}
                style={selectStyle}
              >
                <option value="table">Whatever the table below says</option>
                <option value="wait">Wait until usage is back</option>
                <option value="pair">Another tool and model…</option>
              </select>
              {mode === 'pair' && cfg.fallback && cfg.fallback !== 'none' ? (
                pairEditor(`settings-role-fallback-pair-${role}`, cfg.fallback, (pair) =>
                  setRole(role, { fallback: pair }),
                )
              ) : (
                <span />
              )}
            </React.Fragment>
          );
        })}
      </Box>
      <Typography sx={helpSx}>
        A slice you assign to a model yourself keeps that model for the building step. A choice
        made here for a kind of work wins over the table below.
      </Typography>
        </>
      )}

      <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 1 }} title="fallbacks">
        When a tool and model run out, switch to
      </Typography>
      <Box data-testid="settings-fallbacks-table" sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
        {fallbacks.length === 0 && (
          <Typography data-testid="settings-fallbacks-empty" sx={helpSx}>
            No fallbacks yet: everything waits for its own usage to come back.
          </Typography>
        )}
        {fallbacks.map((rule, index) => {
          const mode = rule.to === 'none' ? 'wait' : 'pair';
          const update = (patch: Partial<FallbackRule>) =>
            setFallbacks((rows) => rows.map((r, i) => (i === index ? { ...r, ...patch } : r)));
          return (
            <Box
              key={index}
              data-testid={`settings-fallback-row-${index}`}
              sx={{
                display: 'grid',
                gridTemplateColumns: '1.3fr 28px 150px 1.3fr 70px',
                gap: 1,
                alignItems: 'center',
              }}
            >
              {pairEditor(
                `settings-fallback-from-${index}`,
                { harness: rule.harness, model: rule.model },
                (pair) => update(pair),
              )}
              <Typography sx={{ fontSize: '12px', textAlign: 'center' }}>→</Typography>
              <select
                className="prism-select"
                aria-label={`When usage runs out, rule ${index + 1}`}
                data-testid={`settings-fallback-mode-${index}`}
                value={mode}
                onChange={(e) =>
                  update({
                    to: e.target.value === 'wait' ? 'none' : { harness: 'opencode', model: '' },
                  })
                }
                style={selectStyle}
              >
                <option value="pair">use</option>
                <option value="wait">wait until usage is back</option>
              </select>
              {rule.to !== 'none' ? (
                pairEditor(`settings-fallback-to-${index}`, rule.to, (pair) => update({ to: pair }))
              ) : (
                <span />
              )}
              <Button
                size="small"
                data-testid={`settings-fallback-remove-${index}`}
                onClick={() => setFallbacks((rows) => rows.filter((_, i) => i !== index))}
                sx={{ height: 28, fontSize: '12px' }}
              >
                Remove
              </Button>
            </Box>
          );
        })}
        <Box>
          <Button
            size="small"
            variant="outlined"
            data-testid="settings-fallback-add"
            onClick={() =>
              setFallbacks((rows) => [
                ...rows,
                {
                  harness: 'claude',
                  model: '',
                  to: { harness: 'opencode', model: '' },
                },
              ])
            }
            sx={{ height: 28, fontSize: '12px' }}
          >
            Add a fallback
          </Button>
        </Box>
      </Box>
      <Typography sx={helpSx}>
        One row per tool and model. A fallback may have its own fallback; a loop is refused when
        the settings are checked.
      </Typography>
        </>
      )}
    </Box>
  );
};
