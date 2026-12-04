import React from 'react';
import { Box, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { StateDefinition } from '../types/prism';

interface StateStepOptionsProps {
  tokens: FacetTokens;
  state: StateDefinition;
  /** IDs of the other states of the machine (targets for "if it fails, go to"). */
  otherStateIds: string[];
  onChange: (patch: Partial<StateDefinition>) => void;
}

type Tri = '' | 'true' | 'false';

const triOf = (value: boolean | null | undefined): Tri =>
  value === true ? 'true' : value === false ? 'false' : '';
const boolOf = (value: string): boolean | null =>
  value === 'true' ? true : value === 'false' ? false : null;

/**
 * The optional keys of one implementation step: what kind of step it is, who does it, where a
 * failure goes and how often it may fail. Every control has an "automatic" choice that leaves
 * the key unset, so PRISM's defaults apply.
 */
export const StateStepOptions: React.FC<StateStepOptionsProps> = ({
  tokens,
  state,
  otherStateIds,
  onChange,
}) => {
  const id = state.id;
  const selectStyle: React.CSSProperties = {
    height: 26,
    fontSize: 12,
    backgroundColor: tokens.contentBg,
    color: tokens.textPrimary,
    border: `1px solid ${tokens.border}`,
    borderRadius: 3,
    padding: '0 4px',
    width: '100%',
  };
  const labelSx = { fontSize: '12px', color: tokens.textMuted };
  const inputSx = { '& .MuiInputBase-root': { fontSize: '12px', height: 26 } };
  const kind = state.kind ?? '';
  const effectiveKind = state.kind ?? (state.agent_spec ? 'agent' : 'human_gate');

  const field = (label: string, control: React.ReactNode) => (
    <Box component="label" sx={{ display: 'flex', flexDirection: 'column', gap: 0.25, minWidth: 0 }}>
      <Typography component="span" sx={labelSx}>
        {label}
      </Typography>
      {control}
    </Box>
  );
  const tri = (testId: string, value: boolean | null | undefined, set: (v: boolean | null) => void) => (
    <select
      className="prism-select"
      data-testid={testId}
      value={triOf(value)}
      onChange={(e) => set(boolOf(e.target.value))}
      style={selectStyle}
    >
      <option value="">automatic</option>
      <option value="true">yes</option>
      <option value="false">no</option>
    </select>
  );

  return (
    <Box
      data-testid={`sm-step-options-${id}`}
      sx={{
        display: 'grid',
        gridTemplateColumns: 'repeat(5, minmax(0, 1fr))',
        gap: 1,
        pl: '36px',
        pr: 1,
        pb: 1,
      }}
    >
      {field(
        'Kind of step',
        <select
          className="prism-select"
          data-testid={`sm-step-kind-${id}`}
          value={kind}
          onChange={(e) =>
            onChange({ kind: (e.target.value || null) as StateDefinition['kind'] })
          }
          style={selectStyle}
        >
          <option value="">automatic ({effectiveKind === 'agent' ? 'an agent' : 'you approve'})</option>
          <option value="agent">an agent works</option>
          <option value="commands">commands run, no agent</option>
          <option value="human_gate">you approve</option>
        </select>,
      )}
      {field(
        'Role (picks the agent)',
        <TextField
          size="small"
          placeholder="automatic"
          value={state.role ?? ''}
          onChange={(e) => onChange({ role: e.target.value.trim() || null })}
          inputProps={{ 'data-testid': `sm-step-role-${id}` }}
          sx={inputSx}
        />,
      )}
      {field(
        'If it fails, go to',
        <select
          className="prism-select"
          data-testid={`sm-step-on-fail-${id}`}
          value={state.on_fail ?? ''}
          onChange={(e) => onChange({ on_fail: e.target.value || null })}
          style={selectStyle}
        >
          <option value="">automatic (the building step before it)</option>
          {otherStateIds.map((other) => (
            <option key={other} value={other}>
              {other}
            </option>
          ))}
          {state.on_fail && !otherStateIds.includes(state.on_fail) && (
            <option value={state.on_fail}>{state.on_fail}</option>
          )}
        </select>,
      )}
      {field(
        'May fail this many times',
        <TextField
          size="small"
          type="number"
          placeholder="automatic"
          value={state.max_rounds ?? ''}
          onChange={(e) => {
            const raw = e.target.value.trim();
            const parsed = Number(raw);
            onChange({
              max_rounds: raw === '' || !Number.isFinite(parsed) || parsed < 0 ? null : Math.floor(parsed),
            });
          }}
          inputProps={{ 'data-testid': `sm-step-max-rounds-${id}`, min: 0 }}
          sx={inputSx}
        />,
      )}
      {field(
        'After that',
        <select
          className="prism-select"
          data-testid={`sm-step-on-exhausted-${id}`}
          value={state.on_exhausted ?? ''}
          onChange={(e) =>
            onChange({ on_exhausted: (e.target.value || null) as StateDefinition['on_exhausted'] })
          }
          style={selectStyle}
        >
          <option value="">automatic (the planner re-plans)</option>
          <option value="planner">the planner re-plans</option>
          <option value="human">ask me</option>
        </select>,
      )}
      {field(
        'Runs',
        <select
          className="prism-select"
          data-testid={`sm-step-scope-${id}`}
          value={state.scope ?? ''}
          onChange={(e) => onChange({ scope: (e.target.value || null) as StateDefinition['scope'] })}
          style={selectStyle}
        >
          <option value="">automatic</option>
          <option value="ticket">for every slice</option>
          <option value="milestone">once per milestone</option>
        </select>,
      )}
      {field(
        'Failed work returns here',
        tri(`sm-step-rework-target-${id}`, state.rework_target, (v) => onChange({ rework_target: v })),
      )}
      {field(
        'Passing it merges the slice',
        tri(`sm-step-merge-gate-${id}`, state.merge_gate, (v) => onChange({ merge_gate: v })),
      )}
      {field(
        'Agent keeps its session',
        tri(`sm-step-resumable-${id}`, state.resumable, (v) => onChange({ resumable: v })),
      )}
      {field(
        'What you are asked to check',
        <TextField
          size="small"
          placeholder={effectiveKind === 'human_gate' ? 'shown with the approval request' : 'only for "you approve" steps'}
          value={state.description ?? ''}
          onChange={(e) => onChange({ description: e.target.value || null })}
          inputProps={{ 'data-testid': `sm-step-description-${id}` }}
          sx={inputSx}
        />,
      )}
    </Box>
  );
};
