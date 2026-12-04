import React, { useEffect, useState } from 'react';
import { Box, Button, Dialog, DialogActions, DialogContent, DialogTitle, IconButton, LinearProgress, Typography } from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import PaidOutlinedIcon from '@mui/icons-material/PaidOutlined';
import { STATUS_VAR } from '../theme/tokens';
import { EmptyState } from './common/EmptyState';
import { roleLabel } from './settings/rolesModel';
import type { FacetTokens } from '../theme/facetTheme';
import type { CostProjection, TokenUsage, WorkspaceActivity } from '../types/prism';
import { getCostProjection } from '../api/prismClient';
import { formatUsd } from './BudgetControls';
import { costUsd, formatCost, formatTokens, sumUsage, totalTokens } from '../utils/format';

interface UsagePanelProps {
  open: boolean;
  tokens: FacetTokens;
  activity: WorkspaceActivity | null;
  /** False with cost tracking and limits off: tokens only, no money. */
  costEnabled?: boolean;
  /** What the build has cost so far, from the budget (falls back to the sum of the usage rows). */
  spentUsd?: number | null;
  /** The spending cap; null when none is set. */
  capUsd?: number | null;
  onClose: () => void;
}

function average(usage: TokenUsage): number {
  return usage.dispatches > 0 ? Math.round(totalTokens(usage) / usage.dispatches) : 0;
}

export const UsagePanel: React.FC<UsagePanelProps> = ({
  open,
  tokens,
  activity,
  costEnabled = true,
  spentUsd = null,
  capUsd = null,
  onClose,
}) => {
  const [projection, setProjection] = useState<CostProjection | null>(null);
  useEffect(() => {
    if (!open || !costEnabled) {
      setProjection(null);
      return;
    }
    let live = true;
    getCostProjection()
      .then((p) => live && setProjection(p))
      .catch(() => live && setProjection(null));
    return () => {
      live = false;
    };
  }, [open, costEnabled, activity]);

  const byModel = activity?.usage_by_model ?? {};
  const byRole = activity?.usage_by_role ?? {};
  const total = sumUsage(byModel);
  const grand = totalTokens(total);

  const byHarness = activity?.usage_by_harness ?? {};
  const onFallback = activity?.usage_on_fallback;
  const fallbackShare =
    grand > 0 && onFallback ? (totalTokens(onFallback) * 100) / grand : 0;

  const table = (
    title: string,
    kind: 'model' | 'role' | 'harness',
    rows: Record<string, TokenUsage>,
    label: (key: string) => string,
  ) => {
    // Cost first: sorted by cost, then by tokens, so rows without a reported cost keep a stable order.
    const sorted = Object.entries(rows).sort(
      (a, b) =>
        (costEnabled ? b[1].cost_micro_usd - a[1].cost_micro_usd : 0) ||
        totalTokens(b[1]) - totalTokens(a[1]),
    );
    const tableCost = sorted.reduce((sum, [, u]) => sum + u.cost_micro_usd, 0);
    const headers = costEnabled
      ? ['', 'Cost', 'Share of cost', 'Tokens', 'Runs', 'Average per run']
      : ['', 'Tokens', 'Runs', 'Average per run'];
    return (
      <Box data-testid={`usage-table-${kind}`}>
        <Typography component="h3" sx={{ fontSize: '14px', fontWeight: 600, mb: 0.75 }}>
          {title}
        </Typography>
        <Box
          sx={{
            display: 'grid',
            gridTemplateColumns: costEnabled
              ? 'minmax(120px, 2fr) 80px minmax(110px, 1.5fr) 80px 56px 100px'
              : 'minmax(120px, 2fr) 80px 56px 100px',
            columnGap: 2,
            rowGap: 0.75,
            fontSize: '13px',
            alignItems: 'center',
          }}
        >
          {headers.map((h, i) => (
            <Typography key={`${h}-${i}`} sx={{ color: tokens.textMuted, fontSize: '12px' }}>
              {h}
            </Typography>
          ))}
          {sorted.map(([key, usage]) => {
            const share = tableCost > 0 ? (usage.cost_micro_usd * 100) / tableCost : 0;
            return (
              <React.Fragment key={key}>
                <Box component="span" data-testid={`usage-row-${kind}-${key}`} sx={{ fontWeight: 600, overflow: 'hidden', textOverflow: 'ellipsis' }}>
                  {label(key)}
                </Box>
                {costEnabled && (
                  <Box component="span" data-testid={`usage-cost-${kind}-${key}`} sx={{ fontWeight: 600 }}>
                    {formatCost(costUsd(usage))}
                  </Box>
                )}
                {costEnabled && (
                  <Box component="span" sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
                    <LinearProgress
                      variant="determinate"
                      value={share}
                      aria-hidden
                      sx={{ flex: 1, height: 6, borderRadius: 1, bgcolor: tokens.chipBg, '& .MuiLinearProgress-bar': { bgcolor: tokens.accent } }}
                    />
                    <Box component="span" data-testid={`usage-share-${kind}-${key}`} sx={{ width: 48, textAlign: 'right' }}>
                      {share.toFixed(1)}%
                    </Box>
                  </Box>
                )}
                <span>
                  {formatTokens(totalTokens(usage))}
                  {usage.estimated ? '*' : ''}
                </span>
                <span>{usage.dispatches}</span>
                <span>{formatTokens(average(usage))}</span>
              </React.Fragment>
            );
          })}
        </Box>
      </Box>
    );
  };

  const fresh = activity?.fresh;
  const resumed = activity?.resumed;
  const spent = spentUsd ?? costUsd(total);
  const capShare = capUsd !== null && capUsd > 0 ? Math.min(100, (spent * 100) / capUsd) : 0;
  const capNear = capUsd !== null && capUsd > 0 && spent >= capUsd * 0.9;
  const stat = (testId: string, value: string, caption: string, color?: string) => (
    <Box data-testid={testId} sx={{ flex: 1, minWidth: 140, p: 3, border: `1px solid ${tokens.border}`, borderRadius: 1.5, bgcolor: tokens.panelBg }}>
      <Typography sx={{ fontSize: '20px', fontWeight: 600, color: color ?? tokens.textPrimary }}>{value}</Typography>
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>{caption}</Typography>
    </Box>
  );

  return (
    <Dialog
      open={open}
      onClose={onClose}
      maxWidth="md"
      fullWidth
      PaperProps={{ 'data-testid': 'usage-panel' } as object}
    >
      <DialogTitle sx={{ display: 'flex', alignItems: 'center', gap: 1, fontSize: '16px', fontWeight: 600 }}>
        <PaidOutlinedIcon fontSize="small" sx={{ color: tokens.textMuted }} />
        <Box component="span" sx={{ flex: 1 }}>What this build has used so far</Box>
        <IconButton size="small" aria-label="Close" onClick={onClose}>
          <CloseIcon fontSize="small" />
        </IconButton>
      </DialogTitle>
      <DialogContent sx={{ display: 'flex', flexDirection: 'column', gap: 3 }}>
        {grand === 0 ? (
          <EmptyState
            testId="usage-empty"
            size="compact"
            icon={<PaidOutlinedIcon fontSize="small" />}
            title="Nothing has been spent yet"
            sentence="Nothing has run yet, so nothing has been spent."
          />
        ) : (
          <>
            <Box data-testid="usage-stats" sx={{ display: 'flex', gap: 3, flexWrap: 'wrap' }}>
              {costEnabled &&
                stat(
                  'usage-stat-spent',
                  formatCost(spent),
                  capUsd !== null ? `of a ${formatUsd(capUsd)} cap` : 'no spending cap set',
                  capNear ? STATUS_VAR.needsYou.fg : undefined,
                )}
              {stat('usage-stat-tokens', formatTokens(grand), 'tokens')}
              {costEnabled &&
                stat(
                  'usage-stat-expected',
                  projection ? `About ${formatUsd(projection.projected_total_usd)}` : '—',
                  'expected at the end',
                )}
            </Box>
            {costEnabled && capUsd !== null && capUsd > 0 && (
              <LinearProgress
                variant="determinate"
                value={capShare}
                data-testid="usage-cap-bar"
                aria-label={`${capShare.toFixed(0)} percent of the spending cap used`}
                sx={{ height: 6, borderRadius: 1, mt: -1.5, bgcolor: tokens.chipBg, '& .MuiLinearProgress-bar': { bgcolor: capNear ? STATUS_VAR.needsYou.solid : STATUS_VAR.running.solid } }}
              />
            )}
            <Typography data-testid="usage-total" sx={{ fontSize: '13px', color: tokens.textMuted, mt: -1 }}>
              {costEnabled && (
                <>
                  Cost so far: <strong>{formatCost(costUsd(total))}</strong> ·{' '}
                </>
              )}
              <strong>{formatTokens(grand)}</strong> tokens ·{' '}
              <strong>{total.dispatches}</strong> agent runs (about{' '}
              {formatTokens(average(total))} tokens per run)
            </Typography>
            {costEnabled && projection && (
              <Typography data-testid="usage-projection" sx={{ fontSize: '13px' }}>
                Still to come: about <strong>{formatUsd(projection.remaining_usd)}</strong> for the{' '}
                {projection.remaining_slices} unfinished tickets, so about{' '}
                <strong>{formatUsd(projection.projected_total_usd)}</strong> in all (likely{' '}
                {formatUsd(projection.low_usd)}–{formatUsd(projection.high_usd)}). Estimated from{' '}
                {projection.source === 'history' ? 'this build’s own history' : 'built-in averages'}
                {projection.price_basis ? `, ${projection.price_basis}` : ''}.
              </Typography>
            )}
            {table('By kind of work', 'role', byRole, roleLabel)}
            {table('By model', 'model', byModel, (key) => key)}
            {Object.keys(byHarness).length > 0 &&
              table('By AI tool', 'harness', byHarness, (key) => key)}
            <Typography data-testid="usage-fallback-share" sx={{ fontSize: '13px' }}>
              Ran on a fallback: <strong>{onFallback?.dispatches ?? 0}</strong> of{' '}
              {total.dispatches} runs, {formatTokens(totalTokens(onFallback))} tokens (
              {fallbackShare.toFixed(1)}% of all tokens).
            </Typography>
            <Box>
              <Typography component="h3" sx={{ fontSize: '14px', fontWeight: 600, mb: 0.5 }}>
                Continued and new agent sessions
              </Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mb: 0.5 }}>
                Continuing an agent&apos;s earlier session is cheaper than briefing a new one.
              </Typography>
              <Typography data-testid="usage-fresh" sx={{ fontSize: '13px' }}>
                New sessions: <strong>{fresh?.dispatches ?? 0}</strong> runs,{' '}
                {formatTokens(fresh ? average(fresh) : 0)} tokens each on average
              </Typography>
              <Typography data-testid="usage-resumed" sx={{ fontSize: '13px' }}>
                Continued sessions: <strong>{resumed?.dispatches ?? 0}</strong> runs,{' '}
                {formatTokens(resumed ? average(resumed) : 0)} tokens each on average
              </Typography>
            </Box>
            {Object.values(byModel).some((u) => u.estimated) && (
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                * includes estimates where the AI tool did not report exact numbers.
              </Typography>
            )}
          </>
        )}
      </DialogContent>
      <DialogActions>
        <Button data-testid="usage-panel-close" variant="contained" onClick={onClose}>
          Close
        </Button>
      </DialogActions>
    </Dialog>
  );
};
