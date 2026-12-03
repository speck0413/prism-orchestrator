import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Box, Button, IconButton, TextField, Typography } from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import LockOutlinedIcon from '@mui/icons-material/LockOutlined';
import TaskAltIcon from '@mui/icons-material/TaskAlt';
import PaidOutlinedIcon from '@mui/icons-material/PaidOutlined';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import type { FacetTokens } from '../../theme/facetTheme';
import { STATUS_VAR } from '../../theme/tokens';
import type { BudgetView, ControlResult, ReleaseMilestone, RunState, Ticket } from '../../types/prism';
import {
  allowAgentCommand,
  decideBudgetRequest,
  raiseRunCap,
  setAgentPermissionMode,
} from '../../api/prismClient';
import { formatResumeTime } from '../../utils/format';
import { formatUsd, parseAmount } from '../BudgetControls';
import { BusyButton } from '../BusyButton';
import { computeAttention } from '../shell/runAttention';
import {
  requestKeyForTicket,
  usageWaitRows,
  type NeedsRequest,
  type RequestKind,
} from './needsYouModel';

/** Colour of "waiting for usage": distinct from stuck (red) and waiting on you. */
export const USAGE_WAIT_COLOR = 'var(--prism-status-usage-fg)';

export interface NeedsYouPanelProps {
  tokens: FacetTokens;
  requests: NeedsRequest[];
  runState: RunState | null;
  runActive: boolean;
  tickets: Ticket[];
  milestones: ReleaseMilestone[];
  budget: BudgetView | null;
  /** A request to scroll to and highlight (a card's "Answer"); `n` changes on every ask. */
  highlight: { key: string | null; ticketId: string | null; n: number } | null;
  onClose: () => void;
  onOpenTicket: (ticketId: string) => void;
  onResolveTicket: (ticketId: string, note: string) => Promise<ControlResult | void>;
  onResolveMilestone: (milestoneId: string, note: string) => Promise<ControlResult | void>;
  onDecideGate: (ticketId: string, approved: boolean, note: string) => Promise<ControlResult>;
  /** Permissions or the budget changed: read the run again. */
  onChanged: (budget?: BudgetView) => void;
  onOpenSpending: () => void;
}

const KIND_ICON: Record<RequestKind, React.ElementType> = {
  permission: LockOutlinedIcon,
  environment: ErrorOutlineIcon,
  decision: PersonOutlineIcon,
  stuck: ErrorOutlineIcon,
  milestone: ErrorOutlineIcon,
  approval: TaskAltIcon,
  'your-turn': PersonOutlineIcon,
  'spend-cap': PaidOutlinedIcon,
  budget: PaidOutlinedIcon,
  other: PersonOutlineIcon,
};

const errMessage = (err: unknown) => (err instanceof Error ? err.message : String(err));

/**
 * The right-hand panel that answers every request for a person. One card per request, built
 * from the same list the run header counts. Each card's buttons are the handlers the old
 * details strip and the inspector had; answering shows a busy button, and the card leaves when
 * the run no longer asks.
 */
export const NeedsYouPanel: React.FC<NeedsYouPanelProps> = ({
  tokens,
  requests,
  runState,
  runActive,
  tickets,
  milestones,
  budget,
  highlight,
  onClose,
  onOpenTicket,
  onResolveTicket,
  onResolveMilestone,
  onDecideGate,
  onChanged,
  onOpenSpending,
}) => {
  const titleRef = useRef<HTMLHeadingElement | null>(null);
  const cardRefs = useRef<Record<string, HTMLElement | null>>({});
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [amounts, setAmounts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [raised, setRaised] = useState<number | null>(null);
  const [marked, setMarked] = useState<string | null>(null);
  const [usageOpen, setUsageOpen] = useState(false);
  const [plannerOpen, setPlannerOpen] = useState(false);

  const usageWaits = useMemo(() => usageWaitRows(runState), [runState]);
  const planner = useMemo(
    () => computeAttention(tickets, milestones, runState).planner,
    [tickets, milestones, runState],
  );

  // Focus moves to the title when the panel opens.
  useEffect(() => {
    titleRef.current?.focus();
  }, []);

  // "Answer" on a card: scroll to its request and mark it for a moment.
  useEffect(() => {
    if (!highlight) return;
    const key =
      highlight.key ?? (highlight.ticketId ? requestKeyForTicket(requests, highlight.ticketId) : null);
    if (!key) return;
    setMarked(key);
    cardRefs.current[key]?.scrollIntoView?.({ block: 'nearest' });
    const timer = window.setTimeout(() => setMarked(null), 2500);
    return () => window.clearTimeout(timer);
    // `requests` is read when the ask arrives, not on every poll.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [highlight?.n]);

  const run = async (key: string, work: () => Promise<unknown>, after?: () => void) => {
    setBusy(key);
    setErrors((prev) => ({ ...prev, [key]: '' }));
    try {
      await work();
      after?.();
    } catch (err) {
      setErrors((prev) => ({ ...prev, [key]: errMessage(err) }));
    } finally {
      setBusy(null);
    }
  };

  const noteOf = (key: string) => (notes[key] ?? '').trim();
  const noteField = (key: string, placeholder: string, testId: string) => (
    <TextField
      size="small"
      fullWidth
      placeholder={placeholder}
      value={notes[key] ?? ''}
      onChange={(e) => setNotes((prev) => ({ ...prev, [key]: e.target.value }))}
      inputProps={{ 'data-testid': testId, 'aria-label': placeholder }}
      sx={{ '& .MuiInputBase-root': { fontSize: '13px' } }}
    />
  );

  const resolve = (r: NeedsRequest) =>
    run(
      r.key,
      async () => {
        const note = noteOf(r.key) || 'Reviewed by a person; continue.';
        if (r.subject?.startsWith('milestone:')) {
          await onResolveMilestone(r.subject.slice('milestone:'.length), note);
        } else if (r.subject) {
          await onResolveTicket(r.subject, note);
        }
      },
      () => setNotes((prev) => ({ ...prev, [r.key]: '' })),
    );

  const renderActions = (r: NeedsRequest) => {
    const isBusy = busy === r.key;
    const sub = r.subject ?? r.key;
    const open = r.ticketId ? (
      <Button
        size="small"
        data-testid={`run-status-open-${r.ticketId}`}
        onClick={() => onOpenTicket(r.ticketId as string)}
      >
        Open {r.ticketId}
      </Button>
    ) : null;
    switch (r.kind) {
      case 'permission':
        return (
          <>
            <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
              <BusyButton
                size="small"
                variant="contained"
                busy={isBusy}
                busyLabel="Allowing…"
                data-testid={`run-status-allow-${sub}`}
                onClick={() =>
                  void run(r.key, async () => {
                    await allowAgentCommand(r.command ?? '');
                    onChanged();
                  })
                }
              >
                Allow {r.command}
              </BusyButton>
              <Button
                size="small"
                disabled={isBusy}
                data-testid={`run-status-allow-everything-${sub}`}
                onClick={() =>
                  void run(r.key, async () => {
                    await setAgentPermissionMode('allow_everything');
                    onChanged();
                  })
                }
              >
                Allow everything instead
              </Button>
            </Box>
            <Typography variant="caption" sx={{ color: tokens.textMuted }}>
              Allow everything lets agents run any command without asking; only for a sandbox,
              container or VM.
            </Typography>
            {noteField(r.key, 'What should happen next? (optional)', `run-status-note-${sub}`)}
            <Box sx={{ display: 'flex', gap: 1 }}>
              <BusyButton
                size="small"
                busy={isBusy}
                busyLabel="Retrying…"
                data-testid={`run-status-resolve-${sub}`}
                onClick={() => void resolve(r)}
              >
                Unblock and retry
              </BusyButton>
              {open}
            </Box>
          </>
        );
      case 'approval':
        return (
          <>
            {noteField(r.key, 'Note (needed when you send it back)', `needs-gate-note-${sub}`)}
            <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
              <BusyButton
                size="small"
                variant="contained"
                busy={isBusy}
                busyLabel="Approving…"
                data-testid={`needs-gate-approve-${sub}`}
                onClick={() =>
                  void run(r.key, () => onDecideGate(sub, true, noteOf(r.key)))
                }
              >
                Approve
              </BusyButton>
              <Button
                size="small"
                color="error"
                disabled={isBusy}
                data-testid={`needs-gate-reject-${sub}`}
                onClick={() => {
                  if (!noteOf(r.key)) {
                    setErrors((prev) => ({
                      ...prev,
                      [r.key]: 'Say what should change, so the work can be corrected.',
                    }));
                    return;
                  }
                  void run(r.key, () => onDecideGate(sub, false, noteOf(r.key)));
                }}
              >
                Send back…
              </Button>
              {open}
            </Box>
          </>
        );
      case 'your-turn':
        return <Box sx={{ display: 'flex', gap: 1 }}>{open}</Box>;
      case 'spend-cap':
        return (
          <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
            {raised === null ? (
              <BusyButton
                size="small"
                variant="contained"
                busy={isBusy}
                busyLabel="Raising…"
                disabled={!budget?.paused_at_cap}
                data-testid="run-spend-cap-raise"
                onClick={() =>
                  void run(r.key, async () => {
                    const next = await raiseRunCap();
                    setRaised(next.cap_usd);
                    onChanged(next);
                  })
                }
              >
                Raise cap to {formatUsd(budget?.raise_to_usd ?? 0)}
              </BusyButton>
            ) : (
              <Typography
                data-testid="run-spend-cap-raised"
                variant="caption"
                sx={{ color: 'var(--prism-status-ok-fg)' }}
              >
                Cap raised to {formatUsd(raised)}. Resume the build to continue.
              </Typography>
            )}
            <Button size="small" data-testid="run-spend-cap-change" onClick={onOpenSpending}>
              Change the amount…
            </Button>
          </Box>
        );
      case 'budget': {
        const req = r.budgetRequest;
        if (!req) return null;
        const typed = amounts[req.id] ?? String(req.proposed_usd);
        const parsed = typed.trim() === '-1' ? -1 : parseAmount(typed);
        return (
          <Box sx={{ display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
            <Typography variant="caption" sx={{ color: tokens.textMuted, flexBasis: '100%' }}>
              Nothing changes until you approve.
            </Typography>
            <TextField
              size="small"
              value={typed}
              onChange={(e) => setAmounts((prev) => ({ ...prev, [req.id]: e.target.value }))}
              inputProps={{
                'data-testid': `budget-request-amount-${req.id}`,
                inputMode: 'decimal',
                'aria-label': 'Amount to approve',
              }}
              sx={{ width: 96, '& .MuiInputBase-root': { fontSize: '13px' } }}
            />
            <BusyButton
              size="small"
              variant="contained"
              busy={isBusy}
              busyLabel="Approving…"
              disabled={parsed === null}
              data-testid={`budget-request-approve-${req.id}`}
              onClick={() =>
                void run(r.key, async () => {
                  const next = await decideBudgetRequest(req.id, true, parsed);
                  onChanged(next);
                })
              }
            >
              Approve
            </BusyButton>
            <Button
              size="small"
              disabled={isBusy}
              data-testid={`budget-request-decline-${req.id}`}
              onClick={() =>
                void run(r.key, async () => {
                  const next = await decideBudgetRequest(req.id, false);
                  onChanged(next);
                })
              }
            >
              Decline
            </Button>
          </Box>
        );
      }
      case 'other':
        return <Box sx={{ display: 'flex', gap: 1 }}>{open}</Box>;
      default:
        // stuck, milestone, environment, decision: a note and one button, plus Open.
        return (
          <>
            {noteField(r.key, 'What should happen next? (optional)', `run-status-note-${sub}`)}
            <Box sx={{ display: 'flex', gap: 1 }}>
              <BusyButton
                size="small"
                variant="contained"
                busy={isBusy}
                busyLabel={r.kind === 'milestone' ? 'Checking…' : 'Retrying…'}
                data-testid={`run-status-resolve-${sub}`}
                onClick={() => void resolve(r)}
              >
                {r.kind === 'milestone' ? 'Check again' : 'Unblock and retry'}
              </BusyButton>
              {open}
            </Box>
          </>
        );
    }
  };

  const card = (r: NeedsRequest) => {
    const tone = r.kind === 'stuck' || r.kind === 'milestone' ? STATUS_VAR.error : STATUS_VAR.needsYou;
    const Icon = KIND_ICON[r.kind];
    const testId =
      r.kind === 'budget' && r.budgetRequest
        ? `budget-request-${r.budgetRequest.id}`
        : r.kind === 'spend-cap'
          ? 'run-spend-cap'
          : r.kind === 'approval' || r.kind === 'your-turn'
            ? `run-status-waiting-${r.subject}`
            : `run-status-needs-${r.subject ?? r.key}`;
    return (
      <Box
        key={r.key}
        ref={(el: HTMLElement | null) => {
          cardRefs.current[r.key] = el;
        }}
        data-testid={testId}
        data-request-kind={r.kind}
        data-highlighted={marked === r.key ? 'true' : undefined}
        sx={{
          p: 1.5,
          borderRadius: '6px',
          border: `1px solid ${marked === r.key ? tone.solid : tokens.border}`,
          borderLeft: `3px solid ${tone.solid}`,
          bgcolor: marked === r.key ? tone.bg : tokens.panelBg,
          boxShadow: marked === r.key ? `0 0 0 2px ${tone.border}` : 'none',
          display: 'flex',
          flexDirection: 'column',
          gap: 1,
          transition: 'background-color 200ms, box-shadow 200ms',
        }}
      >
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.75, color: tone.fg }}>
          <Icon sx={{ fontSize: 16 }} />
          <Typography
            data-testid={`needs-kind-${r.key}`}
            variant="caption"
            sx={{ fontWeight: 600, color: 'inherit' }}
          >
            {r.label}
          </Typography>
        </Box>
        <Typography data-testid={`needs-question-${r.key}`} variant="subtitle1">
          {r.question}
        </Typography>
        {r.command && (
          <Box
            component="code"
            data-testid={`needs-command-${r.key}`}
            sx={(t) => ({
              ...t.prism.mono,
              p: 0.75,
              borderRadius: '4px',
              bgcolor: tokens.cardBg,
              border: `1px solid ${tokens.border}`,
              wordBreak: 'break-all',
            })}
          >
            {r.command}
          </Box>
        )}
        {r.detail && (
          <Typography
            variant="body2"
            data-testid={r.kind === 'spend-cap' ? 'run-spend-cap-text' : `needs-detail-${r.key}`}
            sx={{ color: tokens.textMuted, whiteSpace: 'pre-wrap' }}
          >
            {r.detail}
          </Typography>
        )}
        {renderActions(r)}
        {errors[r.key] && (
          <Typography
            role="alert"
            data-testid={`needs-error-${r.key}`}
            variant="caption"
            sx={{ color: 'var(--prism-status-error-fg)' }}
          >
            {errors[r.key]}
          </Typography>
        )}
      </Box>
    );
  };

  const disclosure = (
    id: string,
    label: string,
    open: boolean,
    toggle: () => void,
    children: React.ReactNode,
  ) => (
    <Box>
      <Button
        size="small"
        data-testid={`needs-${id}-toggle`}
        aria-expanded={open}
        onClick={toggle}
        endIcon={
          <ExpandMoreIcon
            sx={{ transform: open ? 'rotate(180deg)' : 'none', transition: 'transform 120ms' }}
          />
        }
        sx={{ color: tokens.textMuted }}
      >
        {label}
      </Button>
      {open && (
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1, pt: 0.5 }}>{children}</Box>
      )}
    </Box>
  );

  return (
    <Box
      component="aside"
      aria-label="Needs you"
      data-testid="needs-panel"
      sx={{
        width: 340,
        flexShrink: 0,
        display: 'flex',
        flexDirection: 'column',
        bgcolor: tokens.panelBg,
        color: tokens.textPrimary,
        borderLeft: `1px solid ${tokens.border}`,
        overflow: 'hidden',
      }}
    >
      <Box sx={{ display: 'flex', alignItems: 'center', px: 2, pt: 1.5, pb: 0.5, gap: 1 }}>
        <Typography
          ref={titleRef}
          tabIndex={-1}
          variant="h3"
          component="h2"
          data-testid="needs-title"
          sx={{ flex: 1, outline: 'none' }}
        >
          Needs you ({requests.length})
        </Typography>
        <IconButton size="small" aria-label="Close" data-testid="needs-close" onClick={onClose}>
          <CloseIcon fontSize="small" />
        </IconButton>
      </Box>
      <Typography variant="body2" sx={{ px: 2, pb: 1, color: tokens.textMuted }}>
        {requests.length > 0
          ? 'The build keeps going on everything else while these wait. Answer in any order.'
          : 'Nothing needs you right now.'}
      </Typography>
      <Box
        data-testid="run-status-details"
        sx={{ flex: 1, overflowY: 'auto', px: 2, pb: 2, display: 'flex', flexDirection: 'column', gap: 1 }}
      >
        {requests.map(card)}
        {usageWaits.length > 0 &&
          disclosure(
            'usage',
            `Waiting for usage (${usageWaits.length})`,
            usageOpen,
            () => setUsageOpen((v) => !v),
            usageWaits.map((wait) => (
              <Typography
                key={`${wait.pair.harness}/${wait.pair.model}`}
                data-testid={`run-status-usage-${wait.pair.harness}`}
                variant="body2"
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
            )),
          )}
        {planner.length > 0 &&
          disclosure(
            'planner',
            `The planner is dealing with ${planner.length} ${planner.length === 1 ? 'thing' : 'things'}`,
            plannerOpen,
            () => setPlannerOpen((v) => !v),
            planner.map((item) => (
              <Typography
                key={item.subject}
                data-testid={`run-status-planner-${item.subject}`}
                variant="body2"
              >
                <strong style={{ color: 'var(--prism-status-needs-you-fg)' }}>
                  {runActive ? 'Planner is working on it' : 'Planner will handle it'}
                </strong>{' '}
                · {item.label}
                <span style={{ color: tokens.textMuted }}> — {item.reason}</span>
              </Typography>
            )),
          )}
      </Box>
    </Box>
  );
};
