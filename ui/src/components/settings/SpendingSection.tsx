// Settings › Spending: the cap for the whole build, the cap for one agent session and the prices.
// Every field edits the page's draft; the one Save writes them (design spec E2).
import React from 'react';
import { Box, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../../theme/facetTheme';
import type { PrismConfig } from '../../types/prism';
import { RunCapSettings } from '../BudgetControls';
import { PricingSettings } from '../PricingSettings';
import { DEFAULT_RUNNER } from '../AutomationSettingsSection';
import { SettingsCard } from './SettingsParts';

interface SpendingSectionProps {
  tokens: FacetTokens;
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
  /** An action wrote the cap at once: keep the page's saved copy in step. */
  onCapWritten: (cap: number | null) => void;
  savedTick: number;
  /** A save error that is about the cap. */
  capError: string | null;
}

export const SpendingSection: React.FC<SpendingSectionProps> = ({
  tokens,
  draft,
  setDraft,
  onCapWritten,
  savedTick,
  capError,
}) => {
  const runner = { ...DEFAULT_RUNNER, ...(draft.runner ?? {}) };
  const setRunner = (patch: Partial<typeof runner>) =>
    setDraft((prev) => ({ ...prev, runner: { ...DEFAULT_RUNNER, ...(prev.runner ?? {}), ...patch } }));
  const enabled = draft.budget?.enabled !== false;
  const perSession = runner.max_budget_usd_per_dispatch;
  const [sessionText, setSessionText] = React.useState(perSession != null ? String(perSession) : '');
  React.useEffect(() => {
    setSessionText((current) => {
      const typed = Number(current.trim());
      if (perSession == null) return current.trim() === '' || !(typed > 0) ? current : '';
      return typed === perSession ? current : String(perSession);
    });
  }, [perSession]);
  const sessionInvalid = sessionText.trim() !== '' && !(Number(sessionText.trim().replace(/^\$/, '')) > 0);

  return (
    <>
      <SettingsCard testId="settings-section-automation">
        <RunCapSettings
          tokens={tokens}
          cap={runner.max_run_usd ?? null}
          onCapChange={(cap) => setRunner({ max_run_usd: cap })}
          enabled={enabled}
          onEnabledChange={(on) => setDraft((prev) => ({ ...prev, budget: { ...(prev.budget ?? {}), enabled: on } }))}
          onCapWritten={onCapWritten}
          savedTick={savedTick}
          capError={capError}
        />
      </SettingsCard>
      <SettingsCard
        title="Cap for a single agent session"
        lead="One agent run may not cost more than this. Leave it empty for no cap."
        keyName="runner.max_budget_usd_per_dispatch"
      >
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          <Typography component="span" sx={{ fontSize: '13px' }}>$</Typography>
          <TextField
            size="small"
            placeholder="no cap"
            value={sessionText}
            error={sessionInvalid}
            onChange={(e) => {
              const text = e.target.value;
              setSessionText(text);
              const raw = text.trim().replace(/^\$/, '');
              if (raw === '') setRunner({ max_budget_usd_per_dispatch: null });
              else if (Number(raw) > 0) setRunner({ max_budget_usd_per_dispatch: Number(raw) });
            }}
            inputProps={{ 'data-testid': 'settings-runner-budget', inputMode: 'decimal', 'aria-label': 'Cap for a single agent session' }}
            sx={{ width: 140, '& .MuiInputBase-root': { fontSize: '13px', height: 30 } }}
          />
        </Box>
        {sessionInvalid && (
          <Typography data-testid="settings-runner-budget-error" role="alert" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
            Type an amount in dollars, like 1.50.
          </Typography>
        )}
      </SettingsCard>
      {enabled && (
        <SettingsCard title="Prices" testId="settings-section-prices">
          <PricingSettings
            tokens={tokens}
            pricing={draft.pricing ?? null}
            onChange={(pricing) => setDraft((prev) => ({ ...prev, pricing }))}
            savedTick={savedTick}
          />
        </SettingsCard>
      )}
    </>
  );
};
