import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Box, Button, IconButton, Typography } from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import type { FacetTokens } from '../../theme/facetTheme';
import type { BudgetView, ControlResult, ReleaseMilestone, RunState, Ticket } from '../../types/prism';
import { formatResumeTime } from '../../utils/format';
import { RequestCard } from './RequestCard';
import { computeAttention } from '../shell/runAttention';
import { EmptyState } from '../common/EmptyState';
import TaskAltOutlinedIcon from '@mui/icons-material/TaskAltOutlined';
import {
  requestKeyForTicket,
  usageWaitRows,
  type NeedsRequest,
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

  const card = (r: NeedsRequest) => (
    <RequestCard
      key={r.key}
      tokens={tokens}
      request={r}
      budget={budget}
      marked={marked === r.key}
      cardRef={(el) => {
        cardRefs.current[r.key] = el;
      }}
      onOpenTicket={onOpenTicket}
      onResolveTicket={onResolveTicket}
      onResolveMilestone={onResolveMilestone}
      onDecideGate={onDecideGate}
      onChanged={onChanged}
      onOpenSpending={onOpenSpending}
    />
  );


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
      {requests.length > 0 && (
        <Typography variant="body2" sx={{ px: 2, pb: 1, color: tokens.textMuted }}>
          The build keeps going on everything else while these wait. Answer in any order.
        </Typography>
      )}
      <Box
        data-testid="run-status-details"
        sx={{ flex: 1, overflowY: 'auto', px: 2, pb: 2, display: 'flex', flexDirection: 'column', gap: 1 }}
      >
        {requests.length === 0 && (
          <EmptyState
            testId="needs-empty"
            size="compact"
            icon={<TaskAltOutlinedIcon />}
            title="Nothing needs you right now"
            sentence="The build carries on by itself. Questions and decisions show up here when it needs you."
          />
        )}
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
