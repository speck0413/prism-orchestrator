import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Box, Button, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { ControlResult, ReleaseMilestone, RunState, Ticket } from '../types/prism';
import {
  activeUsageWaits,
  computeAttention,
  isSpendCapReached,
  type AttentionItem,
} from './shell/runAttention';
import { allowAgentCommand, setAgentPermissionMode } from '../api/prismClient';
import { formatResumeTime } from '../utils/format';
import { SpendCapCard } from './BudgetControls';

/** Colour of "waiting for usage": distinct from blocked (red) and waiting on you (purple). */
export const USAGE_WAIT_COLOR = 'var(--prism-status-usage-fg)';

interface RunStatusBannerProps {
  tokens: FacetTokens;
  runState: RunState | null;
  /** True while a PRISM run process is active for this workspace. */
  runActive: boolean;
  /** Requests sent to the active run that it has not applied yet. */
  pendingRequests: number;
  tickets: Ticket[];
  milestones: ReleaseMilestone[];
  /** False with cost tracking and limits off: a spending-cap pause is never shown. */
  costEnabled?: boolean;
  /** Last "requested, not yet applied" message, shown until the run catches up. */
  requestNotice: string | null;
  onDismissNotice: () => void;
  onSelectTicket: (ticketId: string) => void;
  onResolveTicket: (ticketId: string, note: string) => Promise<ControlResult | void>;
  onResolveMilestone: (milestoneId: string, note: string) => Promise<ControlResult | void>;
  /** The permissions changed (a command was allowed, everything was allowed): re-read the run. */
  onPermissionsChanged?: () => void;
  /** Changes when the ribbon's "Needs you" command is used: the details open and scroll into view. */
  openRequestToken?: number;
}

export const RunStatusBanner: React.FC<RunStatusBannerProps> = ({
  tokens,
  runState,
  runActive,
  pendingRequests,
  tickets,
  milestones,
  costEnabled = true,
  requestNotice,
  onDismissNotice,
  onSelectTicket,
  onResolveTicket,
  onResolveMilestone,
  onPermissionsChanged,
  openRequestToken = 0,
}) => {
  const [open, setOpen] = useState(false);
  const bannerRef = useRef<HTMLDivElement | null>(null);
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Agent pairs that are out of usage and still being waited for.
  const usageWaits = useMemo(() => activeUsageWaits(runState), [runState]);
  const usageWaitingTickets = useMemo(
    () =>
      tickets.filter(
        (t) =>
          !['verified', 'superseded', 'blocked', 'awaiting_human'].includes(t.status) &&
          Boolean(runState?.tickets[t.id]?.waiting_for_usage),
      ),
    [tickets, runState],
  );
  // A waiting planner or milestone check counts too, even when no slice waits.
  const otherWaiting = usageWaits.flatMap((w) =>
    (w.tickets ?? []).filter((t) => t === 'planner' || t.startsWith('milestone:')),
  );
  const usageWaitCount = usageWaitingTickets.length + otherWaiting.length;

  // The run is idle because everything left waits for a person: PRISM's own notice says until
  // when it waits and how to answer.
  const waitNotice = useMemo(() => {
    if (!runActive) return null;
    const events = runState?.events ?? [];
    for (let i = events.length - 1; i >= 0; i -= 1) {
      if (events[i].event_type === 'human_wait') return events[i].message;
      if (['start', 'resume'].includes(events[i].event_type)) break;
    }
    return null;
  }, [runActive, runState]);

  const { waiting, planner, needsYou } = useMemo(
    () => computeAttention(tickets, milestones, runState),
    [tickets, milestones, runState],
  );

  // Only a change after this mounted opens the details (a remount must not).
  const seenOpenToken = useRef(openRequestToken);
  useEffect(() => {
    if (openRequestToken === seenOpenToken.current) return;
    seenOpenToken.current = openRequestToken;
    setOpen(true);
    bannerRef.current?.scrollIntoView?.({ block: 'nearest' });
  }, [openRequestToken]);

  const usageWaiting = usageWaits.length > 0 && usageWaitCount > 0;
  // The run paused because the spending cap was reached (the last cap event after the last start).
  const spendCapReached = isSpendCapReached(runState, runActive, costEnabled);
  const nothing =
    !spendCapReached &&
    waiting.length === 0 &&
    planner.length === 0 &&
    needsYou.length === 0 &&
    !usageWaiting &&
    !requestNotice;
  if (nothing) return null;

  // The one headline lives in the run header; this strip only holds the details behind it.
  const color =
    needsYou.length > 0
      ? 'var(--prism-status-error-fg)'
      : waiting.length > 0
        ? 'var(--prism-status-needs-you-fg)'
        : usageWaiting
          ? USAGE_WAIT_COLOR
          : 'var(--prism-status-needs-you-fg)';

  const resolve = async (item: AttentionItem) => {
    setBusy(item.subject);
    setError(null);
    try {
      const note = (notes[item.subject] ?? '').trim() || 'Reviewed by a person; continue.';
      if (item.subject.startsWith('milestone:')) {
        await onResolveMilestone(item.subject.slice('milestone:'.length), note);
      } else {
        await onResolveTicket(item.subject, note);
      }
      setNotes((prev) => ({ ...prev, [item.subject]: '' }));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  const allowCommand = async (item: AttentionItem) => {
    if (!item.permissionCommand) return;
    setBusy(item.subject);
    setError(null);
    try {
      await allowAgentCommand(item.permissionCommand);
      onPermissionsChanged?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  const allowEverything = async (item: AttentionItem) => {
    setBusy(item.subject);
    setError(null);
    try {
      await setAgentPermissionMode('allow_everything');
      onPermissionsChanged?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  const chip = (label: string, count: number, chipColor: string, testId: string) =>
    count > 0 ? (
      <span
        data-testid={testId}
        style={{
          padding: '0 6px',
          borderRadius: 2,
          border: `1px solid ${chipColor}`,
          color: chipColor,
          fontSize: 12,
          whiteSpace: 'nowrap',
        }}
      >
        {label}: {count}
      </span>
    ) : null;

  return (
    <Box
      ref={bannerRef}
      data-testid="run-status-banner"
      sx={{
        borderBottom: `1px solid ${tokens.border}`,
        borderLeft: `3px solid ${color}`,
        bgcolor: tokens.panelBg,
        flexShrink: 0,
        maxHeight: '45%',
        overflowY: 'auto',
      }}
    >
      <Box sx={{ px: 2, py: 0.5, display: 'flex', alignItems: 'center', gap: 1.5, flexWrap: 'wrap' }}>
        <Typography sx={{ fontSize: '12px', fontWeight: 600, color: tokens.textMuted }}>Details</Typography>
        {chip('Needs you', needsYou.length, 'var(--prism-status-error-fg)', 'run-status-count-needs')}
        {chip('Waiting on you', waiting.length, 'var(--prism-status-needs-you-fg)', 'run-status-count-waiting')}
        {chip('Planner is handling', planner.length, 'var(--prism-status-needs-you-fg)', 'run-status-count-planner')}
        {usageWaiting &&
          chip('Waiting for usage', usageWaitCount, USAGE_WAIT_COLOR, 'run-status-count-usage')}
        {requestNotice && (
          <Typography data-testid="run-request-notice" sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)' }}>
            {requestNotice}
            {pendingRequests > 0 ? ` (${pendingRequests} waiting to be applied)` : ''}{' '}
            <Box
              component="button"
              type="button"
              data-testid="run-request-notice-dismiss"
              onClick={onDismissNotice}
              sx={{
                border: 'none',
                bgcolor: 'transparent',
                color: tokens.textMuted,
                cursor: 'pointer',
                fontSize: '12px',
                textDecoration: 'underline',
                p: 0,
              }}
            >
              OK
            </Box>
          </Typography>
        )}
        {(waiting.length > 0 || planner.length > 0 || needsYou.length > 0 || usageWaiting) && (
          <Button
            size="small"
            data-testid="run-status-toggle"
            aria-expanded={open}
            onClick={() => setOpen((prev) => !prev)}
            sx={{ ml: 'auto', height: 22, fontSize: '12px', minWidth: 0 }}
          >
            {open ? 'Hide details' : 'Show details'}
          </Button>
        )}
      </Box>

      {waitNotice && needsYou.length + waiting.length > 0 && (
        <Typography
          data-testid="run-status-wait-notice"
          sx={{ px: 2, pb: 0.5, fontSize: '12px', color: tokens.textMuted, whiteSpace: 'pre-wrap' }}
        >
          {waitNotice}
        </Typography>
      )}

      {spendCapReached && (
        <SpendCapCard tokens={tokens} refreshKey={runState?.updated_at_epoch_secs ?? 0} />
      )}

      {open && (
        <Box
          data-testid="run-status-details"
          sx={{ px: 2, pb: 1, display: 'flex', flexDirection: 'column', gap: 1 }}
        >
          {error && (
            <Typography data-testid="run-status-error" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
              {error}
            </Typography>
          )}
          {needsYou.map((item) => (
            <Box
              key={item.subject}
              data-testid={`run-status-needs-${item.subject}`}
              sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}
            >
              <Typography sx={{ fontSize: '12px' }}>
                <strong style={{ color: 'var(--prism-status-error-fg)' }}>Needs you</strong> · {item.label}
              </Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted, whiteSpace: 'pre-wrap' }}>
                {item.reason}
              </Typography>
              {item.permissionCommand && (
                <Box sx={{ display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                  <Button
                    size="small"
                    variant="contained"
                    data-testid={`run-status-allow-${item.subject}`}
                    disabled={busy === item.subject}
                    onClick={() => void allowCommand(item)}
                    sx={{ height: 28, flexShrink: 0, textTransform: 'none' }}
                  >
                    Allow {item.permissionCommand}
                  </Button>
                  <Button
                    size="small"
                    data-testid={`run-status-allow-everything-${item.subject}`}
                    disabled={busy === item.subject}
                    onClick={() => void allowEverything(item)}
                    sx={{ height: 28, flexShrink: 0 }}
                  >
                    Allow everything instead
                  </Button>
                  <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                    Allow everything lets agents run any command without asking; only for a
                    sandbox, container or VM.
                  </Typography>
                </Box>
              )}
              <Box sx={{ display: 'flex', gap: 1 }}>
                <TextField
                  size="small"
                  fullWidth
                  placeholder="What should happen next? (optional)"
                  value={notes[item.subject] ?? ''}
                  onChange={(e) =>
                    setNotes((prev) => ({ ...prev, [item.subject]: e.target.value }))
                  }
                  inputProps={{ 'data-testid': `run-status-note-${item.subject}` }}
                  sx={{ '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
                />
                <Button
                  size="small"
                  variant="contained"
                  data-testid={`run-status-resolve-${item.subject}`}
                  disabled={busy === item.subject}
                  onClick={() => void resolve(item)}
                  sx={{ height: 28, flexShrink: 0 }}
                >
                  {item.subject.startsWith('milestone:') ? 'Check again' : 'Unblock and retry'}
                </Button>
                {!item.subject.startsWith('milestone:') && (
                  <Button
                    size="small"
                    data-testid={`run-status-open-${item.subject}`}
                    onClick={() => onSelectTicket(item.subject)}
                    sx={{ height: 28, flexShrink: 0 }}
                  >
                    Open
                  </Button>
                )}
              </Box>
            </Box>
          ))}
          {usageWaiting &&
            usageWaits.map((wait) => (
              <Typography
                key={`${wait.pair.harness}/${wait.pair.model}`}
                data-testid={`run-status-usage-${wait.pair.harness}`}
                sx={{ fontSize: '12px' }}
              >
                <strong style={{ color: USAGE_WAIT_COLOR }}>
                  Waiting for usage — resumes at {formatResumeTime(wait.resume_at_epoch_secs)}
                </strong>{' '}
                · {wait.pair.harness} / {wait.pair.model}
                {(wait.tickets ?? []).length > 0
                  ? ` · ${(wait.tickets ?? [])
                      .map((t) =>
                        t === 'planner'
                          ? 'the planner'
                          : t.startsWith('milestone:')
                            ? `the check of milestone ${t.slice('milestone:'.length)}`
                            : t,
                      )
                      .join(', ')}`
                  : ''}
                <span style={{ color: tokens.textMuted }}>
                  {' '}
                  — {wait.reason}. Nothing is lost: the build carries on by itself when usage is
                  back.
                </span>
              </Typography>
            ))}
          {waiting.map((ticket) => (
            <Typography
              key={ticket.id}
              data-testid={`run-status-waiting-${ticket.id}`}
              sx={{ fontSize: '12px' }}
            >
              <strong style={{ color: 'var(--prism-status-needs-you-fg)' }}>Waiting on you</strong> · {ticket.id} —{' '}
              {ticket.title}.{' '}
              <Box
                component="button"
                type="button"
                data-testid={`run-status-open-${ticket.id}`}
                onClick={() => onSelectTicket(ticket.id)}
                sx={{
                  border: 'none',
                  bgcolor: 'transparent',
                  color: tokens.focusRing,
                  cursor: 'pointer',
                  fontSize: '12px',
                  textDecoration: 'underline',
                  p: 0,
                }}
              >
                Open it to see where to work and to submit
              </Box>
            </Typography>
          ))}
          {planner.map((item) => (
            <Typography
              key={item.subject}
              data-testid={`run-status-planner-${item.subject}`}
              sx={{ fontSize: '12px' }}
            >
              <strong style={{ color: 'var(--prism-status-needs-you-fg)' }}>
                {runActive ? 'Planner is working on it' : 'Planner will handle it'}
              </strong>{' '}
              · {item.label}
              <span style={{ color: tokens.textMuted }}> — {item.reason}</span>
            </Typography>
          ))}
        </Box>
      )}
    </Box>
  );
};
