import React, { useEffect, useState } from 'react';
import { Box, Button, TextField, Typography } from '@mui/material';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import LockOutlinedIcon from '@mui/icons-material/LockOutlined';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import TaskAltIcon from '@mui/icons-material/TaskAlt';
import RuleFolderOutlinedIcon from '@mui/icons-material/RuleFolderOutlined';
import PaidOutlinedIcon from '@mui/icons-material/PaidOutlined';
import ExtensionOutlinedIcon from '@mui/icons-material/ExtensionOutlined';
import TrendingUpIcon from '@mui/icons-material/TrendingUp';
import type { FacetTokens } from '../../theme/facetTheme';
import { STATUS_VAR } from '../../theme/tokens';
import type { BudgetView, ControlResult, GateBrief } from '../../types/prism';
import {
  allowAgentCommand,
  approveAddon,
  decideBudgetRequest,
  getGateBrief,
  raiseRunCap,
  setAgentPermissionMode,
} from '../../api/prismClient';
import { formatUsd, parseAmount } from '../BudgetControls';
import { MarkdownView } from '../../markdown/MarkdownView';
import { MarkdownField } from '../../markdown/MarkdownField';
import { BusyButton } from '../BusyButton';
import { RunsList } from '../TicketDetailSections';
import type { NeedsRequest, RequestKind } from './needsYouModel';

const KIND_ICON: Record<RequestKind, React.ElementType> = {
  permission: LockOutlinedIcon,
  environment: ErrorOutlineIcon,
  decision: PersonOutlineIcon,
  scope: RuleFolderOutlinedIcon,
  stuck: ErrorOutlineIcon,
  spiral: ErrorOutlineIcon,
  promotion: TrendingUpIcon,
  milestone: ErrorOutlineIcon,
  approval: TaskAltIcon,
  'your-turn': PersonOutlineIcon,
  'spend-cap': PaidOutlinedIcon,
  budget: PaidOutlinedIcon,
  pack_needs_approval: ExtensionOutlinedIcon,
  pack_changed: ExtensionOutlinedIcon,
  pack_failing: ExtensionOutlinedIcon,
  other: PersonOutlineIcon,
};

const errMessage = (err: unknown) => (err instanceof Error ? err.message : String(err));

/** Test ids a host can put on the parts of a card (the Details panel keeps the inspector's own). */
export interface RequestCardIds {
  card?: string;
  note?: string;
  approve?: string;
  reject?: string;
  resolve?: string;
  detail?: string;
  error?: string;
}

export type AnswerKind = 'resolve' | 'approve' | 'reject';

export interface RequestCardProps {
  tokens: FacetTokens;
  request: NeedsRequest;
  budget: BudgetView | null;
  /** The card is marked for a moment (an "Answer" on a board card asked to see it). */
  marked?: boolean;
  /** Adds an "Open T07" button; leave out where the ticket is already open. */
  onOpenTicket?: (ticketId: string) => void;
  onResolveTicket: (ticketId: string, note: string) => Promise<ControlResult | void>;
  onResolveMilestone: (milestoneId: string, note: string) => Promise<ControlResult | void>;
  onDecideGate: (ticketId: string, approved: boolean, note: string) => Promise<ControlResult>;
  /** Permissions or the budget changed: read the run again. */
  onChanged: (budget?: BudgetView) => void;
  onOpenSpending: () => void;
  ids?: RequestCardIds;
  /** The answer went through, with what the run said back. */
  onAnswered?: (kind: AnswerKind, result: ControlResult | void) => void;
  cardRef?: (el: HTMLElement | null) => void;
}

/**
 * One request for a person, with the buttons that answer it. The Needs-you panel lists them;
 * the Details panel shows the one that belongs to its ticket. Same handlers in both places.
 */
export const RequestCard: React.FC<RequestCardProps> = ({
  tokens,
  request: req0,
  budget,
  marked = false,
  onOpenTicket,
  onResolveTicket,
  onResolveMilestone,
  onDecideGate,
  onChanged,
  onOpenSpending,
  ids = {},
  onAnswered,
  cardRef,
}) => {
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [amounts, setAmounts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [raised, setRaised] = useState<number | null>(null);
  const [brief, setBrief] = useState<GateBrief | null>(null);
  const gateTicket = req0.kind === 'approval' ? req0.subject : undefined;
  useEffect(() => {
    if (!gateTicket) return;
    let live = true;
    getGateBrief(gateTicket)
      .then((b) => live && setBrief(b))
      .catch(() => live && setBrief(null));
    return () => {
      live = false;
    };
  }, [gateTicket, req0.gateStep]);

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
  const noteField = (key: string, placeholder: string, testId: string, onSubmit?: (key: string) => void) => (
    <MarkdownField
      minLines={2}
      maxLines={8}
      placeholder={placeholder}
      value={notes[key] ?? ''}
      onChange={(text) => setNotes((prev) => ({ ...prev, [key]: text }))}
      onSubmit={onSubmit && busy !== key ? () => onSubmit(key) : undefined}
      testId={testId}
      ariaLabel={placeholder}
    />
  );

  const resolve = (r: NeedsRequest) =>
    run(
      r.key,
      async () => {
        const note = noteOf(r.key) || 'Reviewed by a person; continue.';
        let result: ControlResult | void = undefined;
        if (r.subject?.startsWith('milestone:')) {
          result = await onResolveMilestone(r.subject.slice('milestone:'.length), note);
        } else if (r.subject) {
          result = await onResolveTicket(r.subject, note);
        }
        onAnswered?.('resolve', result);
      },
      () => setNotes((prev) => ({ ...prev, [r.key]: '' })),
    );

  const renderActions = (r: NeedsRequest) => {
    const isBusy = busy === r.key;
    const sub = r.subject ?? r.key;
    const open = r.ticketId && onOpenTicket ? (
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
            {noteField(r.key, 'What should happen next? (optional)', ids.note ?? `run-status-note-${sub}`, () => void resolve(r))}
            <Box sx={{ display: 'flex', gap: 1 }}>
              <BusyButton
                size="small"
                busy={isBusy}
                busyLabel="Retrying…"
                data-testid={ids.resolve ?? `run-status-resolve-${sub}`}
                onClick={() => void resolve(r)}
              >
                Unblock and retry
              </BusyButton>
              {open}
            </Box>
          </>
        );
      case 'scope':
        return (
          <>
            {noteField(
              r.key,
              'What should the agent do instead? (only for Keep it narrow)',
              ids.note ?? `scope-note-${sub}`,
            )}
            <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
              <BusyButton
                size="small"
                variant="contained"
                busy={isBusy}
                busyLabel="Widening…"
                data-testid={`scope-widen-${sub}`}
                onClick={() =>
                  void run(r.key, async () => {
                    const result = await onResolveTicket(sub, '1');
                    onAnswered?.('resolve', result);
                  })
                }
              >
                Widen the scope
              </BusyButton>
              <Button
                size="small"
                disabled={isBusy}
                data-testid={`scope-narrow-${sub}`}
                onClick={() =>
                  void run(r.key, async () => {
                    const result = await onResolveTicket(sub, `2 ${noteOf(r.key)}`.trim());
                    onAnswered?.('resolve', result);
                  })
                }
              >
                Keep it narrow
              </Button>
              {open}
            </Box>
          </>
        );
      case 'pack_needs_approval':
      case 'pack_changed':
        return (
          <Box sx={{ display: 'flex', gap: 1 }}>
            <BusyButton
              size="small"
              variant="contained"
              busy={isBusy}
              busyLabel="Approving…"
              data-testid={`pack-approve-${sub}`}
              onClick={() =>
                void run(r.key, async () => {
                  await approveAddon(sub);
                  onChanged();
                })
              }
            >
              Approve {sub}
            </BusyButton>
          </Box>
        );
      case 'pack_failing':
        return null;
      case 'approval':
        return (
          <>
            {brief && (
              <Box data-testid={`gate-brief-${sub}`} sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
                <Typography variant="subtitle2" component="h4">
                  Brief
                </Typography>
                <MarkdownView source={brief.text} variant="message" compact testId={`gate-brief-text-${sub}`} />
              </Box>
            )}
            {noteField(r.key, 'Note (needed when you send it back)', ids.note ?? `needs-gate-note-${sub}`, () =>
              void run(r.key, async () => {
                const result = await onDecideGate(sub, true, noteOf(r.key));
                onAnswered?.('approve', result);
              }),
            )}
            <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
              <BusyButton
                size="small"
                variant="contained"
                busy={isBusy}
                busyLabel="Approving…"
                data-testid={ids.approve ?? `needs-gate-approve-${sub}`}
                onClick={() =>
                  void run(r.key, async () => {
                    const result = await onDecideGate(sub, true, noteOf(r.key));
                    onAnswered?.('approve', result);
                  })
                }
              >
                Approve
              </BusyButton>
              <Button
                size="small"
                color="error"
                disabled={isBusy}
                data-testid={ids.reject ?? `needs-gate-reject-${sub}`}
                onClick={() => {
                  if (!noteOf(r.key)) {
                    setErrors((prev) => ({
                      ...prev,
                      [r.key]: 'Say what should change, so the work can be corrected.',
                    }));
                    return;
                  }
                  void run(r.key, async () => {
                    const result = await onDecideGate(sub, false, noteOf(r.key));
                    onAnswered?.('reject', result);
                  });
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
      case 'spiral':
        return (
          <>
            {noteField(r.key, 'A note for the agent when it retries (optional)', ids.note ?? `spiral-note-${sub}`)}
            <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
              <BusyButton
                size="small"
                variant="contained"
                busy={isBusy}
                busyLabel="Retrying…"
                data-testid={`spiral-retry-${sub}`}
                onClick={() =>
                  void run(r.key, async () => {
                    const result = await onResolveTicket(sub, noteOf(r.key) || 'Retry.');
                    onAnswered?.('resolve', result);
                  })
                }
              >
                Retry
              </BusyButton>
              {r.ticketId && onOpenTicket && (
                <Button
                  size="small"
                  disabled={isBusy}
                  data-testid={`spiral-edit-${sub}`}
                  onClick={() => onOpenTicket(r.ticketId as string)}
                >
                  Edit the ticket
                </Button>
              )}
              <Button
                size="small"
                disabled={isBusy}
                data-testid={`spiral-stop-${sub}`}
                onClick={() =>
                  void run(r.key, async () => {
                    const result = await onResolveTicket(sub, 'stop');
                    onAnswered?.('resolve', result);
                  })
                }
              >
                Stop and take it over
              </Button>
            </Box>
          </>
        );
      case 'promotion': {
        const answer = (word: 'approve' | 'decline') =>
          void run(r.key, async () => {
            const result = await onResolveTicket(sub, word);
            onAnswered?.('resolve', result);
          });
        return (
          <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
            <BusyButton
              size="small"
              variant="contained"
              busy={isBusy}
              busyLabel="Approving…"
              data-testid={`promotion-approve-${sub}`}
              onClick={() => answer('approve')}
            >
              Approve
            </BusyButton>
            <Button
              size="small"
              disabled={isBusy}
              data-testid={`promotion-decline-${sub}`}
              onClick={() => answer('decline')}
            >
              Decline
            </Button>
            {open}
          </Box>
        );
      }
      case 'other':
        return <Box sx={{ display: 'flex', gap: 1 }}>{open}</Box>;
      default:
        // stuck, milestone, environment, decision: a note and one button, plus Open.
        return (
          <>
            {noteField(r.key, 'What should happen next? (optional)', ids.note ?? `run-status-note-${sub}`, () => void resolve(r))}
            <Box sx={{ display: 'flex', gap: 1 }}>
              <BusyButton
                size="small"
                variant="contained"
                busy={isBusy}
                busyLabel={r.kind === 'milestone' ? 'Checking…' : 'Retrying…'}
                data-testid={ids.resolve ?? `run-status-resolve-${sub}`}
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
    const tone =
      r.kind === 'stuck' || r.kind === 'spiral' || r.kind === 'milestone' ? STATUS_VAR.error : STATUS_VAR.needsYou;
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
        ref={cardRef}
        data-testid={ids.card ?? testId}
        data-request-kind={r.kind}
        data-highlighted={marked ? 'true' : undefined}
        sx={{
          p: 1.5,
          borderRadius: '6px',
          border: `1px solid ${marked ? tone.solid : tokens.border}`,
          borderLeft: `3px solid ${tone.solid}`,
          bgcolor: marked ? tone.bg : tokens.panelBg,
          boxShadow: marked ? `0 0 0 2px ${tone.border}` : 'none',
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
            data-testid={ids.detail ?? (r.kind === 'spend-cap' ? 'run-spend-cap-text' : `needs-detail-${r.key}`)}
            component="div"
            sx={{ color: tokens.textMuted }}
          >
            <MarkdownView source={r.detail} variant="message" compact testId="request-detail-text" />
          </Typography>
        )}
        {r.runs && r.runs.length > 0 && (
          <Box component="section" aria-label={`Runs of ${r.ticketId ?? r.subject ?? 'this ticket'}`}>
            <Typography variant="caption" component="h4" sx={{ fontWeight: 600, color: tokens.textMuted }}>
              Runs ({r.runs.length})
            </Typography>
            <RunsList tokens={tokens} runs={r.runs} testId={`needs-runs-${r.subject ?? r.key}`} />
          </Box>
        )}
        {renderActions(r)}
        {errors[r.key] && (
          <Typography
            role="alert"
            data-testid={ids.error ?? `needs-error-${r.key}`}
            variant="caption"
            sx={{ color: 'var(--prism-status-error-fg)' }}
          >
            {errors[r.key]}
          </Typography>
        )}
      </Box>
    );
  };
  return card(req0);
};
