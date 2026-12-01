import React from 'react';
import { Box, Switch, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { PrismConfig, RunnerConfig, TestStrategy } from '../types/prism';
import { RunCapSettings } from './BudgetControls';
import { PricingSettings } from './PricingSettings';

interface AutomationSettingsSectionProps {
  tokens: FacetTokens;
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
  sectionSx: object;
}

/** Mirrors `RunnerConfig::default()` in the Rust core. */
export const DEFAULT_RUNNER: RunnerConfig = {
  max_steps_per_ticket: 16,
  backoff_secs: [30, 120, 480],
  thread_budget_chars: 6000,
  max_qa_rounds: 3,
  max_replans_per_subject: 3,
  max_budget_usd_per_dispatch: null,
  max_run_usd: null,
  session_reuse: 'resume',
  resume_max_idle_secs: 3300,
  resume_max_context_tokens: 150000,
};

const DEFAULT_TOOLS = ['Bash', 'Edit', 'Read', 'Write', 'Glob', 'Grep'];

/** Settings for unattended runs: `[runner]`, the Claude Code launch options and `[planning]`. */
export const AutomationSettingsSection: React.FC<AutomationSettingsSectionProps> = ({
  tokens,
  draft,
  setDraft,
  sectionSx,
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

  const permissionMode = draft.harness.claude_permission_mode ?? 'acceptEdits';
  const tools = draft.harness.claude_tools ?? DEFAULT_TOOLS;

  const helpSx = { fontSize: '11px', color: tokens.textMuted };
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
      <Typography sx={labelSx}>{label}</Typography>
      <TextField
        size="small"
        type="number"
        value={Number.isFinite(value) ? value : 0}
        onChange={(e) => {
          const parsed = Number(e.target.value);
          if (Number.isFinite(parsed) && parsed >= 0) onChange(Math.floor(parsed));
        }}
        inputProps={{ 'data-testid': testId, min: 0 }}
        sx={{ '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
      />
      <Typography sx={helpSx}>{help}</Typography>
    </Box>
  );

  const gridSx = { display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: 2 };

  return (
    <Box sx={sectionSx} data-testid="settings-section-automation">
      <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
        Unattended runs: sessions, limits, agent permissions and testing
      </Typography>

      {/* [runner] max_run_usd: saved at once to the workspace config, the rest of the file kept */}
      <RunCapSettings
        tokens={tokens}
        onSaved={(cap) => setRunner({ max_run_usd: cap })}
        onEnabledChange={(enabled) =>
          setDraft((prev) => ({ ...prev, budget: { ...(prev.budget ?? {}), enabled } }))
        }
      />
      {draft.budget?.enabled !== false && (
        <PricingSettings
          tokens={tokens}
          onSaved={(pricing) => setDraft((prev) => ({ ...prev, pricing }))}
        />
      )}

      {/* [runner] */}
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
        How agents are kept going without you ([runner])
      </Typography>
      <Box sx={gridSx}>
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={labelSx}>When an agent is called again</Typography>
          <select
className="prism-select"
            data-testid="settings-runner-session-reuse"
            value={runner.session_reuse}
            onChange={(e) => setRunner({ session_reuse: e.target.value as 'resume' | 'fresh' })}
            style={selectStyle}
          >
            <option value="resume">Continue its earlier session (cheaper)</option>
            <option value="fresh">Always start a new agent</option>
          </select>
          <Typography sx={helpSx}>session_reuse</Typography>
        </Box>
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
          'Times QA may send a slice back',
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
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={labelSx}>Spending cap per agent run (USD)</Typography>
          <TextField
            size="small"
            placeholder="no cap"
            value={runner.max_budget_usd_per_dispatch ?? ''}
            onChange={(e) => {
              const raw = e.target.value.trim();
              if (raw === '') {
                setRunner({ max_budget_usd_per_dispatch: null });
                return;
              }
              const parsed = Number(raw);
              if (Number.isFinite(parsed) && parsed > 0) {
                setRunner({ max_budget_usd_per_dispatch: parsed });
              }
            }}
            inputProps={{ 'data-testid': 'settings-runner-budget', inputMode: 'decimal' }}
            sx={{ '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
          />
          <Typography sx={helpSx}>max_budget_usd_per_dispatch. Empty = no cap.</Typography>
        </Box>
        {numberField(
          'settings-runner-thread-budget',
          'Agent Chat notes shown to each agent (characters)',
          'thread_budget_chars. 0 shows none.',
          runner.thread_budget_chars,
          (v) => setRunner({ thread_budget_chars: v }),
        )}
        {numberField(
          'settings-runner-max-steps',
          'Agent runs allowed per slice',
          'max_steps_per_ticket',
          runner.max_steps_per_ticket,
          (v) => setRunner({ max_steps_per_ticket: Math.max(1, v) }),
        )}
      </Box>

      {/* [harness] Claude Code options */}
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 1 }}>
        What the agents may do on this computer ([harness], Claude Code)
      </Typography>
      <Box sx={gridSx}>
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={labelSx}>Agent permissions</Typography>
          <select
className="prism-select"
            data-testid="settings-harness-permission-mode"
            value={permissionMode}
            onChange={(e) => setHarness({ claude_permission_mode: e.target.value })}
            style={selectStyle}
          >
            <option value="acceptEdits">Edit files only (asks before commands)</option>
            <option value="bypassPermissions">Run without asking (unattended)</option>
            {!['acceptEdits', 'bypassPermissions'].includes(permissionMode) && (
              <option value={permissionMode}>{permissionMode}</option>
            )}
          </select>
          <Typography data-testid="settings-harness-permission-help" sx={helpSx}>
            {permissionMode === 'bypassPermissions'
              ? 'claude_permission_mode = bypassPermissions. Agents can run any command and change any file your account can. Only where that is acceptable.'
              : 'claude_permission_mode = acceptEdits. Agents cannot run tests unattended; the build stops and waits.'}
          </Typography>
        </Box>
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={labelSx}>Lean launch</Typography>
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
            <Switch
              size="small"
              checked={draft.harness.claude_lean ?? true}
              onChange={(e) => setHarness({ claude_lean: e.target.checked })}
              inputProps={{ 'data-testid': 'settings-harness-lean' } as React.InputHTMLAttributes<HTMLInputElement>}
            />
            <Typography sx={{ fontSize: '12px' }}>
              {(draft.harness.claude_lean ?? true) ? 'On' : 'Off'}
            </Typography>
          </Box>
          <Typography sx={helpSx}>
            claude_lean. Leaves out your personal add-ons so every message costs fewer tokens.
          </Typography>
        </Box>
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={labelSx}>Tools the agents get</Typography>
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
            inputProps={{ 'data-testid': 'settings-harness-tools' }}
            sx={{ '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
          />
          <Typography sx={helpSx}>claude_tools, comma-separated. Empty = all tools.</Typography>
        </Box>
      </Box>

      {/* [planning] */}
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 1 }}>
        Testing and the specification ([planning])
      </Typography>
      <Box sx={gridSx}>
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={labelSx}>How work is checked</Typography>
          <select
className="prism-select"
            data-testid="settings-planning-test-strategy"
            value={draft.planning.test_strategy ?? 'e2e_only'}
            onChange={(e) => setPlanning({ test_strategy: e.target.value as TestStrategy })}
            style={selectStyle}
          >
            <option value="e2e_only">End-to-end tests only</option>
            <option value="tdd">Tests first (TDD)</option>
          </select>
          <Typography sx={helpSx}>
            test_strategy. Used for new projects; the steps listed under State machines below are
            what this project actually runs.
          </Typography>
        </Box>
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={labelSx}>Specification file</Typography>
          <TextField
            size="small"
            value={draft.planning.spec_path ?? 'docs/PRD.md'}
            onChange={(e) => setPlanning({ spec_path: e.target.value })}
            inputProps={{ 'data-testid': 'settings-planning-spec-path' }}
            sx={{ '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
          />
          <Typography sx={helpSx}>spec_path. Agents are pointed at it when it exists.</Typography>
        </Box>
      </Box>
    </Box>
  );
};
