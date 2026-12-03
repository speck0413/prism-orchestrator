import { MarkdownView } from '../markdown/MarkdownView';
import React, { useEffect, useState } from 'react';
import { Box, Button, Switch, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { BudgetProposal, BudgetView } from '../types/prism';
import {
  approveBudgetProposal,
  decideBudgetRequest,
  getBudget,
  raiseRunCap,
} from '../api/prismClient';

/** `$40`, `$12.50`: whole dollars without decimals. */
export function formatUsd(value: number): string {
  return Number.isInteger(value) ? `$${value}` : `$${value.toFixed(2)}`;
}

/** The proposal in one line: amount, range and how sure the planner is. */
export function proposalSummary(p: BudgetProposal): string {
  return `Proposed spending cap: ${formatUsd(p.proposed_usd)} (range ${formatUsd(p.low_usd)}–${formatUsd(p.high_usd)}, confidence ${Math.round(p.confidence * 100)}%)`;
}

/** An amount typed by a person: a positive number of USD, else null. */
export function parseAmount(text: string): number | null {
  const n = Number(text.trim().replace(/^\$/, ''));
  return Number.isFinite(n) && n > 0 ? n : null;
}

interface WizardProps {
  tokens: FacetTokens;
  proposal: BudgetProposal;
  /** The cap the person approved (-1 = unlimited), or null while none is. */
  approved: number | null;
  onApprove: (usd: number | null) => void;
}

/** The wizard's review step: the planner's proposed cap, with a one-click approval. */
export const PlanBudgetProposal: React.FC<WizardProps> = ({
  tokens,
  proposal,
  approved,
  onApprove,
}) => {
  const [amount, setAmount] = useState(String(proposal.proposed_usd));
  const [unlimited, setUnlimited] = useState(false);
  useEffect(() => {
    setAmount(String(proposal.proposed_usd));
    setUnlimited(false);
  }, [proposal]);
  const parsed = parseAmount(amount);
  const value = unlimited ? -1 : parsed;
  const muted = { fontSize: '12px', color: tokens.textMuted };
  return (
    <Box
      data-testid="plan-budget-proposal"
      sx={{ p: 1.5, border: `1px solid ${tokens.border}`, borderRadius: '3px', display: 'flex', flexDirection: 'column', gap: 0.75 }}
    >
      <Typography data-testid="plan-budget-summary" sx={{ fontSize: '13px', fontWeight: 600 }}>
        {proposalSummary(proposal)}
      </Typography>
      <Typography data-testid="plan-budget-rationale" sx={muted}>
        <MarkdownView source={proposal.rationale} variant="inline" />
        {proposal.source === 'baseline' ? ' (PRISM’s own estimate; the planner gave none.)' : ''}
      </Typography>
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <TextField
          size="small"
          value={amount}
          disabled={unlimited}
          onChange={(e) => {
            setAmount(e.target.value);
            onApprove(null);
          }}
          error={!unlimited && parsed === null}
          inputProps={{ 'data-testid': 'plan-budget-amount', inputMode: 'decimal', 'aria-label': 'Spending cap in USD' }}
          sx={{ width: 120, '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
        />
        <Typography sx={{ fontSize: '12px' }}>USD</Typography>
        <Switch
          size="small"
          checked={unlimited}
          onChange={(e) => {
            setUnlimited(e.target.checked);
            onApprove(null);
          }}
          inputProps={{ 'data-testid': 'plan-budget-unlimited', 'aria-label': 'Unlimited' } as React.InputHTMLAttributes<HTMLInputElement>}
        />
        <Typography sx={{ fontSize: '12px' }}>Unlimited</Typography>
        <Button
          size="small"
          variant="contained"
          data-testid="plan-budget-approve"
          disabled={value === null}
          onClick={() => onApprove(value)}
          sx={{ height: 28 }}
        >
          Approve cap
        </Button>
        {approved !== null && (
          <Typography data-testid="plan-budget-approved" sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)' }}>
            {approved === -1 ? 'No spending cap (unlimited) will be set.' : `Cap of ${formatUsd(approved)} will be set for the build.`}
          </Typography>
        )}
      </Box>
      <Typography sx={muted}>
        Without approval no cap is set; you can change it any time in Settings.
      </Typography>
    </Box>
  );
};

/** Tells the rest of the app (status bar, banner, usage panel) that cost tracking was switched. */
export const COST_TRACKING_EVENT = 'prism-cost-tracking';

interface SettingsProps {
  tokens: FacetTokens;
  /** The cap in the page's draft: -1 unlimited, a positive amount, or null (not set). */
  cap: number | null;
  onCapChange: (cap: number | null) => void;
  /** Cost tracking and limits, in the draft. */
  enabled: boolean;
  onEnabledChange: (enabled: boolean) => void;
  /** An action that wrote the cap at once (approve a proposal or a request): the page keeps what it shows in step. */
  onCapWritten?: (cap: number | null) => void;
  /** Changes after each save, so what is on disk is read again. */
  savedTick?: number;
  /** A save error about the cap, shown next to the field. */
  capError?: string | null;
}

/**
 * Settings › Spending: the cap for the whole run (a field of the page's draft), what was spent,
 * the planner's proposal and the open requests (actions that act at once, as the busy pattern).
 */
export const RunCapSettings: React.FC<SettingsProps> = ({
  tokens,
  cap,
  onCapChange,
  enabled,
  onEnabledChange,
  onCapWritten,
  savedTick = 0,
  capError = null,
}) => {
  const [view, setView] = useState<BudgetView | null>(null);
  const [amount, setAmount] = useState(() => (cap !== null && cap > 0 ? String(cap) : ''));
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [edits, setEdits] = useState<Record<string, string>>({});
  const unlimited = cap === -1;

  // The draft changed from outside this field (Discard, an approved proposal): show it.
  useEffect(() => {
    setAmount((current) => {
      if (cap === null) return parseAmount(current) === null ? current : '';
      if (cap === -1) return current;
      return parseAmount(current) === cap ? current : String(cap);
    });
  }, [cap]);

  useEffect(() => {
    let live = true;
    getBudget()
      .then((v) => {
        if (live) setView(v);
      })
      .catch((e) => live && setError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
  }, [savedTick]);

  const act = async (work: () => Promise<BudgetView>, done: string) => {
    setError(null);
    setMessage(null);
    try {
      const next = await work();
      setView(next);
      setMessage(done);
      onCapWritten?.(next.mode === 'unlimited' ? -1 : next.cap_usd);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const parsed = parseAmount(amount);
  const invalid = !unlimited && amount.trim() !== '' && parsed === null;
  const muted = { fontSize: '12px', color: tokens.textMuted };
  const stateText =
    view === null
      ? ''
      : view.mode === 'unset'
        ? 'Not set (no limit)'
        : view.mode === 'unlimited'
          ? 'Unlimited'
          : `${formatUsd(view.cap_usd ?? 0)} for the whole run`;

  return (
    <Box data-testid="settings-budget" sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}>
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
        <Switch
          size="small"
          checked={enabled}
          onChange={(e) => onEnabledChange(e.target.checked)}
          inputProps={{ 'data-testid': 'settings-cost-tracking', 'aria-label': 'Cost tracking and limits' } as React.InputHTMLAttributes<HTMLInputElement>}
        />
        <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>Cost tracking and limits</Typography>
      </Box>
      <Typography data-testid="settings-cost-tracking-help" sx={muted}>
        {enabled
          ? 'On: costs are shown, estimated before a build, and a spending cap can pause it. Turn off to stop all of that; what agents report is still recorded quietly.'
          : 'Off: no spending cap, no cost estimates or budget questions, no price look-ups. What agents report is still recorded, and turning this on shows it again.'}
      </Typography>
      {enabled && (<>
      <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5, maxWidth: 520 }} title="runner.max_run_usd">
        <Typography component="label" htmlFor="settings-run-cap" sx={{ fontSize: '13px', fontWeight: 600 }}>
          Spending cap for the whole build
        </Typography>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
          <Typography component="span" sx={{ fontSize: '13px' }}>$</Typography>
          <TextField
            size="small"
            placeholder="not set"
            value={unlimited ? '' : amount}
            disabled={unlimited}
            onChange={(e) => {
              const text = e.target.value;
              setAmount(text);
              if (text.trim() === '') onCapChange(null);
              else {
                const n = parseAmount(text);
                if (n !== null) onCapChange(n);
              }
            }}
            error={invalid || Boolean(capError)}
            inputProps={{ id: 'settings-run-cap', 'data-testid': 'settings-run-cap', inputMode: 'decimal', 'aria-label': 'Spending cap for the whole build' }}
            sx={{ width: 140, '& .MuiInputBase-root': { fontSize: '13px', height: 30 } }}
          />
          <Switch
            size="small"
            checked={unlimited}
            onChange={(e) => onCapChange(e.target.checked ? -1 : parsed)}
            inputProps={{ 'data-testid': 'settings-run-cap-unlimited', 'aria-label': 'No limit' } as React.InputHTMLAttributes<HTMLInputElement>}
          />
          <Typography sx={{ fontSize: '13px' }}>No limit</Typography>
        </Box>
        {(invalid || capError) && (
          <Typography data-testid="settings-run-cap-field-error" role="alert" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
            {invalid ? 'Type an amount in dollars, like 15 or 12.50.' : capError}
          </Typography>
        )}
        <Typography data-testid="settings-run-cap-state" sx={muted}>
          Now: {stateText}
          {view?.run_override_usd != null ? ` · this run only: ${view.run_override_usd === -1 ? 'unlimited' : formatUsd(view.run_override_usd)}` : ''}
        </Typography>
        <Typography data-testid="settings-run-cap-spent" sx={{ fontSize: '12px' }}>
          Spent so far: {view ? `$${view.spent_usd.toFixed(2)}` : '…'}
        </Typography>
        <Typography sx={muted}>
          When the build reaches the cap it pauses and asks you; running agents finish first. No limit
          never pauses.
        </Typography>
        {view?.problem && (
          <Typography data-testid="settings-run-cap-problem" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
            {view.problem}
          </Typography>
        )}
        {message && (
          <Typography data-testid="settings-run-cap-saved" sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)' }}>
            {message}
          </Typography>
        )}
        {error && (
          <Typography data-testid="settings-run-cap-error" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
            {error}
          </Typography>
        )}
      </Box>

      {view?.proposal && (
        <Box data-testid="settings-budget-proposal" sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={{ fontSize: '12px' }}>
            {proposalSummary(view.proposal)}
          </Typography>
          <Typography sx={muted}>
            <MarkdownView source={view.proposal.rationale} variant="inline" />
          </Typography>
          <Box>
            <Button
              size="small"
              data-testid="settings-budget-approve-proposal"
              onClick={() =>
                void act(() => approveBudgetProposal(null), 'Proposed cap approved and saved.')
              }
              sx={{ height: 26 }}
            >
              Approve {formatUsd(view.proposal.proposed_usd)}
            </Button>
          </Box>
        </Box>
      )}

      {(view?.requests ?? []).map((r) => (
        <Box
          key={r.id}
          data-testid={`budget-request-${r.id}`}
          sx={{ p: 1, border: `1px solid ${tokens.border}`, borderRadius: '3px', display: 'flex', flexDirection: 'column', gap: 0.5, maxWidth: 520 }}
        >
          <Typography sx={{ fontSize: '12px' }}>
            <strong>{r.requested_by}</strong> asks for a cap of{' '}
            <strong>{r.proposed_usd === -1 ? 'unlimited' : formatUsd(r.proposed_usd)}</strong>
          </Typography>
          <Typography sx={muted}>{r.reason}</Typography>
          <Typography sx={muted}>Nothing changes until you approve.</Typography>
          <Box sx={{ display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
            <TextField
              size="small"
              value={edits[r.id] ?? String(r.proposed_usd)}
              onChange={(e) => setEdits((prev) => ({ ...prev, [r.id]: e.target.value }))}
              inputProps={{ 'data-testid': `budget-request-amount-${r.id}`, inputMode: 'decimal', 'aria-label': 'Amount to approve' }}
              sx={{ width: 100, '& .MuiInputBase-root': { fontSize: '12px', height: 26 } }}
            />
            <Button
              size="small"
              variant="contained"
              data-testid={`budget-request-approve-${r.id}`}
              disabled={(edits[r.id] ?? '') !== '' && parseAmount(edits[r.id]) === null && edits[r.id].trim() !== '-1'}
              onClick={() => {
                const typed = (edits[r.id] ?? String(r.proposed_usd)).trim();
                const usd = typed === '-1' ? -1 : parseAmount(typed);
                if (usd === null) return;
                void act(() => decideBudgetRequest(r.id, true, usd), `Request ${r.id} approved.`);
              }}
              sx={{ height: 26 }}
            >
              Approve
            </Button>
            <Button
              size="small"
              data-testid={`budget-request-decline-${r.id}`}
              onClick={() => void act(() => decideBudgetRequest(r.id, false), `Request ${r.id} declined.`)}
              sx={{ height: 26 }}
            >
              Decline
            </Button>
          </Box>
        </Box>
      ))}
      </>)}
    </Box>
  );
};

interface RaiseProps {
  tokens: FacetTokens;
  /** Changes whenever the run state does, so the amounts are read again. */
  refreshKey: number;
}

/** The pause card for a reached spending cap, with a one-click raise. */
export const SpendCapCard: React.FC<RaiseProps> = ({ tokens, refreshKey }) => {
  const [view, setView] = useState<BudgetView | null>(null);
  const [raised, setRaised] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    getBudget()
      .then((v) => live && setView(v))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [refreshKey]);

  if (!view) return null;
  const raise = async () => {
    setBusy(true);
    setError(null);
    try {
      const next = await raiseRunCap();
      setRaised(next.cap_usd);
      setView(next);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Box
      data-testid="run-spend-cap"
      sx={{ px: 2, py: 0.5, display: 'flex', alignItems: 'center', gap: 1.5, flexWrap: 'wrap' }}
    >
      <Typography data-testid="run-spend-cap-text" sx={{ fontSize: '12px' }}>
        <strong style={{ color: 'var(--prism-status-needs-you-fg)' }}>Spending cap reached</strong> · spent ${view.spent_usd.toFixed(2)}
        {view.cap_usd !== null ? ` of ${formatUsd(view.cap_usd)}` : ''}. Nothing new starts until the cap is raised.
      </Typography>
      {raised === null ? (
        <Button
          size="small"
          variant="contained"
          data-testid="run-spend-cap-raise"
          disabled={busy || !view.paused_at_cap}
          onClick={() => void raise()}
          sx={{ height: 24, fontSize: '12px' }}
        >
          Raise cap to {formatUsd(view.raise_to_usd)}
        </Button>
      ) : (
        <Typography data-testid="run-spend-cap-raised" sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)' }}>
          Cap raised to {formatUsd(raised)}. Resume the build to continue.
        </Typography>
      )}
      {error && (
        <Typography data-testid="run-spend-cap-error" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
          {error}
        </Typography>
      )}
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
        Or set another amount in Settings.
      </Typography>
    </Box>
  );
};
