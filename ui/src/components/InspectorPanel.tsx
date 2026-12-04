import React, { useEffect, useMemo, useState } from 'react';
import {
  Box,
  Button,
  IconButton,
  Typography,
} from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import SendOutlinedIcon from '@mui/icons-material/SendOutlined';
import type { FacetTokens } from '../theme/facetTheme';
import { STATUS_VAR } from '../theme/tokens';
import {
  ConversationSection,
  CostSection,
  DetailsSection,
  DoneWhenSection,
  EvidenceSection,
  InternalsDisclosure,
  RunsSection,
  YourWorkSection,
} from './TicketDetailSections';
import { MarkdownView } from '../markdown/MarkdownView';
import { MarkdownField } from '../markdown/MarkdownField';
import { RequestCard } from './panels/RequestCard';
import { getTicketEvidence } from '../api/prismClient';
import type { NeedsRequest } from './panels/needsYouModel';
import { detailsRequest } from './detailsModel';
import type { CardView } from './board/cardState';
import { formatResumeTime } from '../utils/format';
import { ModelPicker } from './models/ModelPicker';
import { useModelCatalog } from './models/useModelCatalog';
import { harnessWords, modelDisplayName, modelVia } from '../utils/words';
import type {
  EvidenceRow,
  BoardEntry,
  BudgetView,
  ControlResult,
  EscalationRecord,
  PlanningChatResponse,
  QueuedFeedbackItem,
  ScopeView,
  Ticket,
  TicketRunState,
  TicketUsage,
} from '../types/prism';

interface InspectorPanelProps {
  tokens: FacetTokens;
  ticket: Ticket;
  availableModels: string[];
  modelAliases?: Record<string, string>;
  modelsVerified?: boolean;
  contextLimits: Record<string, number>;
  feedbackQueue: QueuedFeedbackItem[];
  escalation?: EscalationRecord | null;
  lastPlanningResponse?: PlanningChatResponse | null;
  /** What the ticket is doing right now, in words (the same text its board card shows). */
  now: CardView;
  /** Everything the run asks of a person; this ticket's own request leads the panel. */
  requests?: NeedsRequest[];
  budget?: BudgetView | null;
  /** A command asked to show a part that sits inside the closed "Details". */
  reveal?: { testid: string; n: number } | null;
  onClose: () => void;
  onOverrideModel: (ticketId: string, model: string) => Promise<void> | void;
  onRefreshModels?: () => Promise<void> | void;
  onQueueFeedback: (ticketId: string, message: string, source: string) => void;
  onResolveEscalation?: (
    ticketId: string,
    resolutionNote: string,
  ) => Promise<ControlResult | void> | void;
  onResolveMilestone?: (milestoneId: string, note: string) => Promise<ControlResult | void>;
  /** The scope this ticket works in, when it has one. */
  scope?: ScopeView | null;
  onRequestsChanged?: (budget?: BudgetView) => void;
  onOpenSpending?: () => void;
  boardEntries?: BoardEntry[];
  ticketUsage?: TicketUsage | null;
  ticketRunState?: TicketRunState | null;
  workspaceRoot?: string;
  /** The AI tool this project runs on: a ticket runs there, so only its models can be chosen. */
  projectHarness?: string;
  onSubmitTicket?: (ticketId: string, summary: string) => Promise<ControlResult>;
  /** Approve or reject a ticket parked at a human gate. */
  onDecideGate?: (ticketId: string, approved: boolean, note: string) => Promise<ControlResult>;
  onDispatchPlanningChat?: (
    prompt: string,
    ticketIds?: string[],
    contextKind?: string,
  ) => Promise<PlanningChatResponse | null>;
}

/** Ids inside the request card keep the names the inspector has always used. */
const GATE_IDS = {
  card: 'inspector-gate',
  note: 'inspector-gate-note',
  approve: 'inspector-gate-approve',
  reject: 'inspector-gate-reject',
  detail: 'inspector-gate-step',
  error: 'inspector-gate-notice',
};
const STUCK_IDS = {
  card: 'inspector-escalation-banner',
  note: 'inspector-escalation-note',
  resolve: 'inspector-resolve-escalation-btn',
};

const NOW_TONE: Record<CardView['state'], 'running' | 'needsYou' | 'error' | 'usage' | 'waiting' | 'ok'> = {
  idle: 'waiting',
  active: 'running',
  needs: 'needsYou',
  failed: 'error',
  usage: 'usage',
  paused: 'waiting',
  done: 'ok',
  replaced: 'waiting',
};

export const InspectorPanel: React.FC<InspectorPanelProps> = ({
  tokens,
  ticket,
  modelsVerified = false,
  contextLimits,
  feedbackQueue,
  escalation = null,
  lastPlanningResponse = null,
  now,
  requests = [],
  budget = null,
  reveal = null,
  onClose,
  onOverrideModel,
  onRefreshModels,
  onQueueFeedback,
  onResolveEscalation,
  onResolveMilestone,
  scope = null,
  onRequestsChanged,
  onOpenSpending,
  onDispatchPlanningChat,
  boardEntries = [],
  ticketUsage = null,
  ticketRunState = null,
  workspaceRoot = '',
  projectHarness,
  onSubmitTicket,
  onDecideGate,
}) => {
  const [resolveNotice, setResolveNotice] = useState<string | null>(null);
  const [gateNotice, setGateNotice] = useState<string | null>(null);
  const [internalsOpen, setInternalsOpen] = useState(false);
  const [evidence, setEvidence] = useState<EvidenceRow[]>([]);
  useEffect(() => {
    let live = true;
    getTicketEvidence(ticket.id, workspaceRoot || undefined)
      .then((rows) => live && setEvidence(rows))
      .catch(() => live && setEvidence([]));
    return () => {
      live = false;
    };
  }, [ticket.id, ticket.status, workspaceRoot]);
  useEffect(() => {
    setResolveNotice(null);
    setGateNotice(null);
  }, [ticket.id]);
  useEffect(() => {
    if (reveal?.testid === 'inspector-owned-paths') setInternalsOpen(true);
  }, [reveal?.n, reveal?.testid]);

  const request = useMemo(
    () => detailsRequest(ticket, requests, escalation),
    [ticket, requests, escalation],
  );
  const usageWait =
    ticket.status !== 'blocked' && ticket.status !== 'verified'
      ? (ticketRunState?.waiting_for_usage ?? null)
      : null;

  const [chatInput, setChatInput] = useState('');
  const [dispatching, setDispatching] = useState(false);
  const [planningError, setPlanningError] = useState<string | null>(null);
  const catalog = useModelCatalog(workspaceRoot || undefined);
  const [overrideError, setOverrideError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const ticketFeedback = feedbackQueue.filter((item) => item.ticket_id === ticket.id);
  const queuedTicketFeedback = ticketFeedback.filter((item) => item.status === 'queued');
  const ceiling =
    contextLimits[ticket.model_assignment.model] ?? contextLimits.default ?? 100000;

  const handleModelChange = async (nextModel: string) => {
    setOverrideError(null);
    try {
      await onOverrideModel(ticket.id, nextModel);
    } catch (err) {
      setOverrideError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleRefresh = async () => {
    if (!onRefreshModels) return;
    setRefreshing(true);
    setOverrideError(null);
    try {
      await onRefreshModels();
    } finally {
      setRefreshing(false);
    }
  };

  const handleSubmitChat = (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!chatInput.trim()) return;
    onQueueFeedback(ticket.id, chatInput.trim(), 'planning_chat');
    setChatInput('');
  };

  const handleDispatchFeedbackClick = async () => {
    if (!onDispatchPlanningChat) return;
    setDispatching(true);
    setPlanningError(null);
    try {
      await onDispatchPlanningChat(
        `Process queued planning feedback for ticket ${ticket.id}`,
        [ticket.id],
        'kanban_feedback',
      );
    } catch (err) {
      setPlanningError(err instanceof Error ? err.message : String(err));
    } finally {
      setDispatching(false);
    }
  };

  const isHuman = ticket.assignee === 'human';
  const tone = STATUS_VAR[NOW_TONE[now.state]];
  const muted = { color: tokens.textMuted };

  return (
    <Box
      component="aside"
      aria-label="Ticket details"
      data-testid="facet-inspector"
      sx={{
        width: 340,
        flexShrink: 0,
        display: 'flex',
        flexDirection: 'column',
        bgcolor: tokens.panelBg,
        color: tokens.textPrimary,
        borderLeft: `1px solid ${tokens.border}`,
        overflow: 'hidden',
        '@media (max-width: 1180px)': { width: 300 },
      }}
    >
      <Box
        sx={{
          px: 2,
          pt: 1.5,
          pb: 1,
          display: 'flex',
          alignItems: 'flex-start',
          gap: 1,
          borderBottom: `1px solid ${tokens.border}`,
          flexShrink: 0,
        }}
      >
        <Box sx={{ flex: 1, minWidth: 0 }}>
          <Typography
            variant="caption"
            data-testid="inspector-ticket-id"
            sx={(t) => ({ ...t.prism.mono, color: tokens.textMuted, display: 'block' })}
          >
            {ticket.id}
          </Typography>
          <Typography
            variant="h3"
            component="h2"
            data-testid="inspector-title"
            sx={{ wordBreak: 'break-word' }}
          >
            {ticket.title}
          </Typography>
        </Box>
        <IconButton
          size="small"
          aria-label="Close details"
          data-testid="inspector-close-btn"
          onClick={onClose}
        >
          <CloseIcon fontSize="small" />
        </IconButton>
      </Box>

      <Box
        sx={{
          flex: 1,
          minHeight: 0,
          overflowY: 'auto',
          p: 2,
          display: 'flex',
          flexDirection: 'column',
          gap: 2,
        }}
      >
        {/* The one request this ticket makes of a person leads the panel. */}
        {request && (
          <RequestCard
            tokens={tokens}
            // The runs have their own section here.
            request={{ ...request, runs: undefined }}
            budget={budget}
            ids={request.kind === 'approval' ? GATE_IDS : request.kind === 'stuck' ? STUCK_IDS : undefined}
            onResolveTicket={async (id, note) => (onResolveEscalation ? await onResolveEscalation(id, note) : undefined)}
            onResolveMilestone={onResolveMilestone ?? (async () => undefined)}
            onDecideGate={onDecideGate ?? (async () => Promise.reject(new Error('Approving needs the desktop app.')))}
            onChanged={(next) => onRequestsChanged?.(next)}
            onOpenSpending={() => onOpenSpending?.()}
            onAnswered={(kind, result) => {
              if (kind === 'resolve') {
                // While a run is active the answer is only requested; say so.
                setResolveNotice(result && !result.applied ? result.message : null);
              } else if (result) {
                setGateNotice(result.message);
              }
            }}
          />
        )}
        {gateNotice && (
          <Typography
            data-testid="inspector-gate-notice"
            role="status"
            variant="body2"
            sx={{ color: 'var(--prism-status-ok-fg)' }}
          >
            {gateNotice}
          </Typography>
        )}
        {resolveNotice && (
          <Typography
            data-testid="inspector-escalation-requested"
            role="status"
            variant="body2"
            sx={{ color: 'var(--prism-status-ok-fg)' }}
          >
            {resolveNotice}
          </Typography>
        )}

        {ticket.description && (
          <Box data-testid="inspector-description" sx={{ ...muted }}>
            <MarkdownView source={ticket.description} variant="message" compact />
          </Box>
        )}

        {scope && (
          <DetailsSection tokens={tokens} title="Scope" testId="inspector-scope">
            <Typography variant="subtitle1" data-testid="inspector-scope-name">
              {scope.display_name}
              {scope.enabled === false ? ' (switched off)' : ''}
            </Typography>
            <Typography variant="body2" sx={muted}>
              May change <code>{scope.change.join(', ')}</code>
              {(scope.read ?? []).length > 0 ? ` · can read ${(scope.read ?? []).length} more place${(scope.read ?? []).length === 1 ? '' : 's'}` : ''}
            </Typography>
          </DetailsSection>
        )}

        <DetailsSection tokens={tokens} title="What is happening now" testId="inspector-now">
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
            <Box
              component="span"
              data-testid="inspector-status"
              data-state={now.state}
              sx={{
                px: 1,
                py: 0.25,
                borderRadius: '999px',
                bgcolor: tone.bg,
                color: tone.fg,
                border: `1px solid ${tone.border}`,
                fontSize: '13px',
                lineHeight: '18px',
                fontWeight: 600,
              }}
            >
              {now.line ?? now.spoken}
            </Box>
            {now.elapsed && (
              <Typography variant="caption" sx={muted}>
                {now.elapsed}
              </Typography>
            )}
            {now.usageChip && (
              <Typography variant="caption" sx={muted}>
                {now.usageChip}
              </Typography>
            )}
          </Box>
          {usageWait && (
            <Box
              data-testid="inspector-usage-wait"
              sx={{
                p: 1.25,
                borderRadius: '6px',
                bgcolor: STATUS_VAR.usage.bg,
                border: `1px solid ${STATUS_VAR.usage.border}`,
              }}
            >
              <Typography variant="body2" sx={{ fontWeight: 600, color: STATUS_VAR.usage.fg }}>
                Waiting for usage — resumes at {formatResumeTime(usageWait.resume_at_epoch_secs)}
              </Typography>
              <Typography variant="caption" sx={{ display: 'block' }}>
                {modelDisplayName(usageWait.model, catalog.entries)} through {harnessWords(usageWait.harness)} is out of
                usage and nothing else is set to take over. This ticket is not blocked: it continues by
                itself when usage is back.
              </Typography>
            </Box>
          )}
        </DetailsSection>

        <DoneWhenSection tokens={tokens} ticket={ticket} />
        <EvidenceSection tokens={tokens} rows={evidence} />

        <DetailsSection tokens={tokens} title="Who builds it" testId="inspector-model-section">
          <Box sx={{ display: 'flex', alignItems: 'baseline', gap: 1, flexWrap: 'wrap' }}>
            <Typography variant="subtitle1" data-testid="inspector-assignee">
              {isHuman ? 'You' : modelDisplayName(ticket.model_assignment.model, catalog.entries)}
            </Typography>
            {!isHuman && (
              <Typography variant="caption" sx={muted}>
                {modelVia(ticket.model_assignment.model, catalog.entries).split(' · ')[1] ?? ''}
              </Typography>
            )}
          </Box>
          {!isHuman && (
            <Typography
              data-testid="inspector-model-rationale"
              variant="body2"
              sx={muted}
            >
              {ticket.model_assignment.rationale}
            </Typography>
          )}
          <Box>
            <Box
              sx={{
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                gap: 1,
                mb: 0.5,
              }}
            >
              <Typography
                component="span"
                variant="caption"
                sx={muted}
              >
                Change the model
              </Typography>
              <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5 }}>
                <Typography
                  data-testid="inspector-models-status"
                  variant="caption"
                  sx={{ color: modelsVerified ? 'var(--prism-status-ok-fg)' : tokens.textMuted }}
                >
                  {modelsVerified ? 'Model list verified' : 'Model list unverified'}
                </Typography>
                {onRefreshModels && (
                  <IconButton
                    size="small"
                    aria-label="Refresh models"
                    data-testid="inspector-refresh-models-btn"
                    disabled={refreshing}
                    onClick={() => void handleRefresh()}
                  >
                    <RefreshOutlinedIcon fontSize="small" />
                  </IconButton>
                )}
              </Box>
            </Box>
            <ModelPicker
              testId="inspector-model-override"
              label={`Who builds ${ticket.id}`}
              value={ticket.model_assignment.model}
              workspaceRoot={workspaceRoot || undefined}
              lockHarness={projectHarness}
              onChange={(choice) => void handleModelChange(choice.model)}
            />
            {overrideError && (
              <Typography
                data-testid="inspector-model-error"
                role="alert"
                variant="caption"
                sx={{ color: 'var(--prism-status-error-fg)', display: 'block', mt: 0.5 }}
              >
                {overrideError}
              </Typography>
            )}
          </Box>
        </DetailsSection>

        <CostSection tokens={tokens} ticketUsage={ticketUsage} ticketRunState={ticketRunState} />
        <RunsSection tokens={tokens} ticketRunState={ticketRunState} />

        {isHuman && (
          <YourWorkSection
            tokens={tokens}
            ticket={ticket}
            ticketRunState={ticketRunState}
            workspaceRoot={workspaceRoot}
            onSubmitTicket={onSubmitTicket}
          />
        )}

        <DetailsSection
          tokens={tokens}
          title={`Note for the planner (${ticketFeedback.length})`}
          testId="inspector-planning-chat"
        >
          {ticketFeedback.length === 0 ? (
            <Typography variant="body2" sx={muted}>
              No notes for {ticket.id} yet. Write one below, or use the card menu on the board.
            </Typography>
          ) : (
            <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
              {ticketFeedback.map((item) => (
                <Box
                  key={item.id}
                  data-testid="inspector-feedback-item"
                  sx={{
                    p: 1,
                    borderRadius: '4px',
                    bgcolor: tokens.cardBg,
                    border: `1px solid ${tokens.border}`,
                  }}
                >
                  <MarkdownView source={item.message} variant="message" compact />
                  <Typography variant="caption" sx={{ ...muted, display: 'block', mt: 0.5 }}>
                    {item.status === 'queued' ? 'Waiting to be sent' : 'Sent'} ·{' '}
                    {item.source === 'planning_chat' ? 'from Details' : item.source.replace(/_/g, ' ')}
                  </Typography>
                </Box>
              ))}
            </Box>
          )}

          <Box
            component="form"
            onSubmit={handleSubmitChat}
            sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}
          >
            <MarkdownField
              placeholder={`Something to change about ${ticket.id}…`}
              value={chatInput}
              onChange={setChatInput}
              onSubmit={() => handleSubmitChat()}
              testId="inspector-chat-input"
              ariaLabel="Note for the planner"
            />
            <Box sx={{ display: 'flex', justifyContent: 'space-between', gap: 1 }}>
              {onDispatchPlanningChat && (
                <Button
                  type="button"
                  variant="outlined"
                  size="small"
                  data-testid="inspector-send-all-feedback-btn"
                  disabled={dispatching || queuedTicketFeedback.length === 0}
                  onClick={() => void handleDispatchFeedbackClick()}
                >
                  {dispatching ? 'Sending…' : `Send all (${queuedTicketFeedback.length})`}
                </Button>
              )}
              <Button
                type="submit"
                variant="contained"
                size="small"
                data-testid="inspector-chat-submit"
                disabled={!chatInput.trim()}
                endIcon={<SendOutlinedIcon fontSize="small" />}
                sx={{ ml: 'auto' }}
              >
                Add note
              </Button>
            </Box>
          </Box>

          {planningError && (
            <Typography role="alert" variant="caption" sx={{ color: 'var(--prism-status-error-fg)' }}>
              {planningError}
            </Typography>
          )}

          {lastPlanningResponse && (
            <Box
              data-testid="inspector-planning-response"
              sx={{
                p: 1,
                borderRadius: '4px',
                bgcolor: tokens.cardBg,
                border: `1px solid ${tokens.accent}`,
              }}
            >
              <Typography variant="caption" sx={{ fontWeight: 600, color: tokens.focusRing, display: 'block' }}>
                The planner replied ({modelDisplayName(lastPlanningResponse.model, catalog.entries)})
              </Typography>
              <MarkdownView source={lastPlanningResponse.summary} variant="message" compact />
            </Box>
          )}
        </DetailsSection>

        <ConversationSection tokens={tokens} ticket={ticket} boardEntries={boardEntries} />

        <InternalsDisclosure
          tokens={tokens}
          ticket={ticket}
          boardEntries={boardEntries}
          ticketRunState={ticketRunState}
          workspaceRoot={workspaceRoot}
          contextCeiling={ceiling}
          open={internalsOpen}
          onToggle={() => setInternalsOpen((v) => !v)}
        />
      </Box>
    </Box>
  );
};
