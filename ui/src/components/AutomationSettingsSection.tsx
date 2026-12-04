import React from 'react';
import { Box, Switch, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { PrismConfig, RunnerConfig, TestStrategy } from '../types/prism';
import { SettingsCard } from './settings/SettingsParts';

interface AutomationSettingsSectionProps {
  tokens: FacetTokens;
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
  sectionSx: object;
  /** Which of the page's sections this renders: How work flows, or the tools the agents get. */
  part: 'flow' | 'tools';
}

/** Mirrors `RunnerConfig::default()` in the Rust core. */
export const DEFAULT_RUNNER: RunnerConfig = {
  max_steps_per_ticket: 16,
  backoff_secs: [30, 120, 480],
  thread_budget_chars: 2400,
  max_qa_rounds: 3,
  max_replans_per_subject: 3,
  max_budget_usd_per_dispatch: null,
  max_run_usd: null,
  session_reuse: 'resume',
  resume_max_idle_secs: 3300,
  resume_max_context_tokens: 150000,
};

export const DEFAULT_TOOLS = ['Bash', 'Edit', 'Read', 'Write', 'Glob', 'Grep'];

/** Settings for unattended runs: `[runner]`, the Claude Code launch options and `[planning]`. */
export const AutomationSettingsSection: React.FC<AutomationSettingsSectionProps> = ({
  tokens,
  draft,
  setDraft,
  sectionSx,
  part,
}) => {
  const runner: RunnerConfig = { ...DEFAULT_RUNNER, ...(draft.runner ?? {}) };
  const setRunner = (patch: Partial<RunnerConfig>) =>
    setDraft((prev) => ({
      ...prev,
      runner: { ...DEFAULT_RUNNER, ...(prev.runner ?? {}), ...patch },
    }));
  const setHarness = (patch: Partial<PrismConfig['harness']>) =>
    setDraft((prev) => ({ ...prev, harness: { ...prev.harness, ...patch } }));
  const setPlanning = (patch: Partial<PrismConfig['planning']>) =>
    setDraft((prev) => ({ ...prev, planning: { ...prev.planning, ...patch } }));

  const tools = draft.harness.claude_tools ?? DEFAULT_TOOLS;

  const helpSx = { fontSize: '12px', color: tokens.textMuted };
  /** A help line whose first word is the config key: the key goes to the tooltip. */
  const keyHelp = (text: string) => {
    const m = /^([a-z_]+)(?:[.,]\s*)?(.*)$/s.exec(text);
    return (
      <Typography sx={helpSx} title={m?.[1]}>
        {m && m[2] ? m[2] : m ? '' : text}
      </Typography>
    );
  };
  const labelSx = { fontSize: '12px', fontWeight: 600 };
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

  const numberField = (
    testId: string,
    label: string,
    help: string,
    value: number,
    onChange: (value: number) => void,
  ) => (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
      <Typography component="label" htmlFor={testId} sx={labelSx}>
        {label}
      </Typography>
      <TextField
        size="small"
        type="number"
        value={Number.isFinite(value) ? value : 0}
        onChange={(e) => {
          const parsed = Number(e.target.value);
          if (Number.isFinite(parsed) && parsed >= 0) onChange(Math.floor(parsed));
        }}
        inputProps={{ 'data-testid': testId, id: testId, min: 0 }}
        sx={{ '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
      />
      {keyHelp(help)}
    </Box>
  );

  const gridSx = { display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: 2 };

  if (part === 'tools') {
    return (
      <Box sx={sectionSx} data-testid="settings-section-automation-tools">
        <Typography variant="subtitle1" component="h3">
          Tools the agents get
        </Typography>
        <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
          Applies to Claude Code. What the agents may run is set above.
        </Typography>
        <Box sx={gridSx}>
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography component="label" htmlFor="settings-harness-tools" sx={labelSx}>
            Tools the agents get
          </Typography>
          <TextField
            size="small"
            value={tools.join(', ')}
            onChange={(e) =>
              setHarness({
                claude_tools: e.target.value
                  .split(',')
                  .map((t) => t.trim())
                  .filter(Boolean),
              })
            }
            inputProps={{ 'data-testid': 'settings-harness-tools', id: 'settings-harness-tools' }}
            sx={{ '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
          />
          {keyHelp('claude_tools, comma-separated. Empty = all tools.')}
        </Box>
        </Box>
      </Box>
    );
  }

  const field = (label: string, control: React.ReactNode, help: string, htmlFor?: string) => (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
      <Typography component="label" htmlFor={htmlFor} sx={{ ...labelSx, fontSize: '13px' }}>
        {label}
      </Typography>
      {control}
      {keyHelp(help)}
    </Box>
  );

  return (
    <>
      <SettingsCard title="How work is checked" testId="settings-section-automation-flow">
        <Box sx={gridSx}>
          {field(
            'How work is checked',
            <select
              id="settings-planning-test-strategy"
              className="prism-select"
              data-testid="settings-planning-test-strategy"
              value={draft.planning.test_strategy ?? 'e2e_only'}
              onChange={(e) => setPlanning({ test_strategy: e.target.value as TestStrategy })}
              style={selectStyle}
            >
              <option value="e2e_only">Try it in the real app (end to end)</option>
              <option value="tdd">Tests first, then the real app</option>
            </select>,
            'test_strategy. Used for new projects; the steps in Advanced, Step editor, are what this project actually runs.',
            'settings-planning-test-strategy',
          )}
          {field(
            'Specification file',
            <TextField
              size="small"
              value={draft.planning.spec_path ?? 'docs/PRD.md'}
              onChange={(e) => setPlanning({ spec_path: e.target.value })}
              inputProps={{ 'data-testid': 'settings-planning-spec-path', id: 'settings-planning-spec-path' }}
              sx={{ '& .MuiInputBase-root': { fontSize: '13px', height: 30 } }}
            />,
            'spec_path. Agents are pointed at it when it exists.',
            'settings-planning-spec-path',
          )}
        </Box>
      </SettingsCard>

      <SettingsCard title="When an agent is called again" lead="Keeping agents going without you." testId="settings-section-automation-session">
        <Box sx={gridSx}>
          {field(
            'Session reuse',
            <select
              id="settings-runner-session-reuse"
              className="prism-select"
              data-testid="settings-runner-session-reuse"
              value={runner.session_reuse}
              onChange={(e) => setRunner({ session_reuse: e.target.value as 'resume' | 'fresh' })}
              style={selectStyle}
            >
              <option value="resume">Continue its earlier session (cheaper)</option>
              <option value="fresh">Always start a new agent</option>
            </select>,
            'session_reuse',
            'settings-runner-session-reuse',
          )}
          {numberField(
            'settings-runner-resume-idle',
            'Start fresh after idle for (seconds)',
            'resume_max_idle_secs. Just under an hour keeps the prompt cache warm.',
            runner.resume_max_idle_secs,
            (v) => setRunner({ resume_max_idle_secs: v }),
          )}
          {numberField(
            'settings-runner-resume-context',
            'Start fresh above this context size (tokens)',
            'resume_max_context_tokens',
            runner.resume_max_context_tokens,
            (v) => setRunner({ resume_max_context_tokens: v }),
          )}
          {numberField(
            'settings-runner-max-qa-rounds',
            'Times QA may send a ticket back',
            'max_qa_rounds. After that the planner re-scopes it. 0 = no limit.',
            runner.max_qa_rounds,
            (v) => setRunner({ max_qa_rounds: v }),
          )}
          {numberField(
            'settings-runner-max-replans',
            'Planner attempts before asking you',
            'max_replans_per_subject. 0 turns the automatic planner off.',
            runner.max_replans_per_subject,
            (v) => setRunner({ max_replans_per_subject: v }),
          )}
          {numberField(
            'settings-runner-thread-budget',
            'Activity notes shown to each agent (characters)',
            'thread_budget_chars. 0 shows none.',
            runner.thread_budget_chars,
            (v) => setRunner({ thread_budget_chars: v }),
          )}
          {numberField(
            'settings-runner-max-steps',
            'Agent sessions allowed per ticket',
            'max_steps_per_ticket',
            runner.max_steps_per_ticket,
            (v) => setRunner({ max_steps_per_ticket: Math.max(1, v) }),
          )}
        </Box>
      </SettingsCard>

      <SettingsCard title="Lean start" testId="settings-section-automation-lean">
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          <Switch
            size="small"
            checked={draft.harness.claude_lean ?? true}
            onChange={(e) => setHarness({ claude_lean: e.target.checked })}
            inputProps={{ 'data-testid': 'settings-harness-lean', 'aria-label': 'Lean start' } as React.InputHTMLAttributes<HTMLInputElement>}
          />
          <Typography sx={{ fontSize: '13px' }}>{(draft.harness.claude_lean ?? true) ? 'On' : 'Off'}</Typography>
        </Box>
        {keyHelp('claude_lean. Leaves out your personal add-ons so every message costs fewer tokens.')}
      </SettingsCard>
    </>
  );
};
