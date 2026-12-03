import React, { useEffect, useState } from 'react';
import { Box, Button, Dialog, DialogActions, DialogContent, DialogTitle, Typography } from '@mui/material';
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
  onClose: () => void;
}

const ROLE_LABELS: Record<string, string> = {
  planner: 'Planning',
  implement: 'Building',
  test_author: 'Writing tests first',
  qa: 'Reviewing (QA)',
  milestone_e2e: 'Milestone check (E2E)',
  other: 'Other',
};

function average(usage: TokenUsage): number {
  return usage.dispatches > 0 ? Math.round(totalTokens(usage) / usage.dispatches) : 0;
}

export const UsagePanel: React.FC<UsagePanelProps> = ({
  open,
  tokens,
  activity,
  costEnabled = true,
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
    return (
      <Box data-testid={`usage-table-${kind}`}>
        <Typography sx={{ fontSize: '12px', fontWeight: 700, mb: 0.5 }}>{title}</Typography>
        <Box
          sx={{
            display: 'grid',
            gridTemplateColumns: costEnabled
              ? 'minmax(140px, 2fr) 80px 1.5fr 80px 70px 90px'
              : 'minmax(140px, 2fr) 80px 70px 90px',
            columnGap: 1,
            rowGap: 0.5,
            fontSize: '12px',
            alignItems: 'center',
          }}
        >
          {(costEnabled
            ? ['', 'Cost', 'Share of cost', 'Tokens', 'Runs', 'Avg per run']
            : ['', 'Tokens', 'Runs', 'Avg per run']
          ).map((h) => (
            <span key={h} style={{ color: tokens.textMuted, fontSize: 12, paddingLeft: h === 'Tokens' ? 12 : 0 }}>
              {h}
            </span>
          ))}
          {sorted.map(([key, usage]) => {
            const share = tableCost > 0 ? (usage.cost_micro_usd * 100) / tableCost : 0;
            return (
              <React.Fragment key={key}>
                <span
                  data-testid={`usage-row-${kind}-${key}`}
                  style={{ fontWeight: 600, overflow: 'hidden', textOverflow: 'ellipsis' }}
                >
                  {label(key)}
                </span>
                {costEnabled && (
                <span data-testid={`usage-cost-${kind}-${key}`} style={{ fontWeight: 600 }}>
                  {formatCost(costUsd(usage))}
                </span>
                )}
                {costEnabled && (
                <span style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                  <span
                    style={{
                      flex: 1,
                      height: 6,
                      background: 'transparent',
                      border: `1px solid ${tokens.border}`,
                      borderRadius: 2,
                      overflow: 'hidden',
                    }}
                  >
                    <span
                      style={{
                        display: 'block',
                        height: '100%',
                        width: `${share}%`,
                        background: tokens.accent,
                      }}
                    />
                  </span>
                  <span data-testid={`usage-share-${kind}-${key}`} style={{ width: 44, textAlign: 'right' }}>
                    {share.toFixed(1)}%
                  </span>
                </span>
                )}
                <span style={{ paddingLeft: 12 }}>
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

  return (
    <Dialog
      open={open}
      onClose={onClose}
      maxWidth="md"
      fullWidth
      PaperProps={{ 'data-testid': 'usage-panel' } as object}
    >
      <DialogTitle>
        What this build has used so far
      </DialogTitle>
      <DialogContent sx={{ display: 'flex', flexDirection: 'column', gap: 2.5 }}>
        {grand === 0 ? (
          <Typography data-testid="usage-empty" sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Nothing has run yet, so nothing has been spent.
          </Typography>
        ) : (
          <>
            <Typography data-testid="usage-total" sx={{ fontSize: '13px' }}>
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
              <Typography data-testid="usage-projection" sx={{ fontSize: '12px' }}>
                Still to come: about <strong>{formatUsd(projection.remaining_usd)}</strong> for the{' '}
                {projection.remaining_slices} unfinished slices, so about{' '}
                <strong>{formatUsd(projection.projected_total_usd)}</strong> in all (likely{' '}
                {formatUsd(projection.low_usd)}–{formatUsd(projection.high_usd)}). Estimated from{' '}
                {projection.source === 'history' ? 'this build’s own history' : 'built-in averages'}
                {projection.price_basis ? `, ${projection.price_basis}` : ''}.
              </Typography>
            )}
            {table('By model', 'model', byModel, (key) => key)}
            {table('By kind of work', 'role', byRole, (key) => ROLE_LABELS[key] ?? key)}
            {Object.keys(byHarness).length > 0 &&
              table('By agent tool', 'harness', byHarness, (key) => key)}
            <Typography data-testid="usage-fallback-share" sx={{ fontSize: '12px' }}>
              Ran on a fallback: <strong>{onFallback?.dispatches ?? 0}</strong> of{' '}
              {total.dispatches} runs, {formatTokens(totalTokens(onFallback))} tokens (
              {fallbackShare.toFixed(1)}% of all tokens).
            </Typography>
            <Box>
              <Typography sx={{ fontSize: '12px', fontWeight: 700, mb: 0.5 }}>
                Continued vs new agent sessions
              </Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mb: 0.5 }}>
                Continuing an agent&apos;s earlier session is cheaper than briefing a new one.
              </Typography>
              <Typography data-testid="usage-fresh" sx={{ fontSize: '12px' }}>
                New sessions: <strong>{fresh?.dispatches ?? 0}</strong> runs,{' '}
                {formatTokens(fresh ? average(fresh) : 0)} tokens each on average
              </Typography>
              <Typography data-testid="usage-resumed" sx={{ fontSize: '12px' }}>
                Continued sessions: <strong>{resumed?.dispatches ?? 0}</strong> runs,{' '}
                {formatTokens(resumed ? average(resumed) : 0)} tokens each on average
              </Typography>
            </Box>
            {Object.values(byModel).some((u) => u.estimated) && (
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                * includes estimates where the agent tool did not report exact numbers.
              </Typography>
            )}
          </>
        )}
      </DialogContent>
      <DialogActions>
        <Button data-testid="usage-panel-close" onClick={onClose}>
          Close
        </Button>
      </DialogActions>
    </Dialog>
  );
};
