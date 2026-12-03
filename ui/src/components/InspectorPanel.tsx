import React, { useEffect, useState } from 'react';
import {
  Box,
  Button,
  FormControl,
  IconButton,
  MenuItem,
  Select,
  TextField,
  Typography,
} from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import SmartToyOutlinedIcon from '@mui/icons-material/SmartToyOutlined';
import SendOutlinedIcon from '@mui/icons-material/SendOutlined';
import WarningAmberOutlinedIcon from '@mui/icons-material/WarningAmberOutlined';
import type { FacetTokens } from '../theme/facetTheme';
import { TicketDetailSections } from './TicketDetailSections';
import { formatResumeTime, statusLabel } from '../utils/format';
import type {
  BoardEntry,
  ControlResult,
  EscalationRecord,
  PlanningChatResponse,
  QueuedFeedbackItem,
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
  onClose: () => void;
  onOverrideModel: (ticketId: string, model: string) => Promise<void> | void;
  onRefreshModels?: () => Promise<void> | void;
  onQueueFeedback: (ticketId: string, message: string, source: string) => void;
  onResolveEscalation?: (
    ticketId: string,
    resolutionNote: string,
  ) => Promise<ControlResult | void> | void;
  boardEntries?: BoardEntry[];
  ticketUsage?: TicketUsage | null;
  ticketRunState?: TicketRunState | null;
  workspaceRoot?: string;
  onSubmitTicket?: (ticketId: string, summary: string) => Promise<ControlResult>;
  /** Approve or reject a ticket parked at a human gate. */
  onDecideGate?: (ticketId: string, approved: boolean, note: string) => Promise<ControlResult>;
  onDispatchPlanningChat?: (
    prompt: string,
    ticketIds?: string[],
    contextKind?: string,
  ) => Promise<PlanningChatResponse | null>;
}

export const InspectorPanel: React.FC<InspectorPanelProps> = ({
  tokens,
  ticket,
  availableModels,
  modelAliases = {},
  modelsVerified = false,
  contextLimits,
  feedbackQueue,
  escalation = null,
  lastPlanningResponse = null,
  onClose,
  onOverrideModel,
  onRefreshModels,
  onQueueFeedback,
  onResolveEscalation,
  onDispatchPlanningChat,
  boardEntries = [],
  ticketUsage = null,
  ticketRunState = null,
  workspaceRoot = '',
  onSubmitTicket,
  onDecideGate,
}) => {
  const [resolveNotice, setResolveNotice] = useState<string | null>(null);
  useEffect(() => setResolveNotice(null), [ticket.id]);
  const [gateNote, setGateNote] = useState('');
  const [gateBusy, setGateBusy] = useState(false);
  const [gateNotice, setGateNotice] = useState<{ text: string; error: boolean } | null>(null);
  useEffect(() => {
    setGateNote('');
    setGateNotice(null);
  }, [ticket.id]);
  const awaitingApproval =
    ticket.status === 'awaiting_human' ? (ticketRunState?.awaiting_approval ?? null) : null;
  const usageWait =
    ticket.status !== 'blocked' && ticket.status !== 'verified'
      ? (ticketRunState?.waiting_for_usage ?? null)
      : null;
  const decideGate = async (approved: boolean) => {
    if (!onDecideGate) return;
    if (!approved && !gateNote.trim()) {
      setGateNotice({ text: 'Say what should change before rejecting.', error: true });
      return;
    }
    setGateBusy(true);
    setGateNotice(null);
    try {
      const result = await onDecideGate(ticket.id, approved, gateNote.trim());
      setGateNotice({ text: result.message, error: false });
      setGateNote('');
    } catch (err) {
      setGateNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    } finally {
      setGateBusy(false);
    }
  };
  const [chatInput, setChatInput] = useState('');
  const [escalationNote, setEscalationNote] = useState('');
  const [resolving, setResolving] = useState(false);
  const [dispatching, setDispatching] = useState(false);
  const [planningError, setPlanningError] = useState<string | null>(null);
  const [overrideError, setOverrideError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const ticketFeedback = feedbackQueue.filter(
    (item) => item.ticket_id === ticket.id,
  );
  const queuedTicketFeedback = ticketFeedback.filter(
    (item) => item.status === 'queued',
  );
  const showEscalationBanner =
    ticket.status === 'blocked' || (escalation !== null && !escalation.resolved);
  const ceiling =
    contextLimits[ticket.model_assignment.model] ??
    contextLimits.default ??
    100000;

  const aliasesForModel = (model: string): string[] =>
    Object.entries(modelAliases)
      .filter(([, target]) => target === model)
      .map(([alias]) => alias)
      .sort();

  const currentModelInPool = availableModels.includes(
    ticket.model_assignment.model,
  );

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

  const handleSubmitChat = (e: React.FormEvent) => {
    e.preventDefault();
    if (!chatInput.trim()) return;
    onQueueFeedback(ticket.id, chatInput.trim(), 'planning_chat');
    setChatInput('');
  };

  const handleResolveEscalationClick = async () => {
    if (!onResolveEscalation) return;
    setResolving(true);
    try {
      const result = await onResolveEscalation(
        ticket.id,
        escalationNote.trim() || 'Spec updated and approved to resume.',
      );
      setEscalationNote('');
      // While a run is active the resolution is only requested; the state shown is not final yet.
      setResolveNotice(result && !result.applied ? result.message : null);
    } finally {
      setResolving(false);
    }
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

  return (
    <Box
      component="aside"
      aria-label="Ticket inspector"
      data-testid="facet-inspector"
      sx={{
        width: 264,
        minWidth: 250,
        maxWidth: 272,
        flexShrink: 0,
        display: 'flex',
        flexDirection: 'column',
        bgcolor: tokens.panelBg,
        color: tokens.textPrimary,
        borderLeft: `1px solid ${tokens.border}`,
        overflow: 'hidden',
      }}
    >
      {/* Inspector Header */}
      <Box
        sx={{
          height: 30,
          px: 2,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          borderBottom: `1px solid ${tokens.border}`,
          flexShrink: 0,
        }}
      >
        <Typography sx={{ fontSize: '12px', fontWeight: 700 }}>
          INSPECTOR — {ticket.id}
        </Typography>
        <IconButton
          size="small"
          aria-label="Close inspector"
          data-testid="inspector-close-btn"
          onClick={onClose}
          sx={{ width: 22, height: 22, color: tokens.textMuted }}
        >
          <CloseIcon sx={{ fontSize: 14 }} />
        </IconButton>
      </Box>

      {/* Scrollable Inspector Body */}
      <Box
        sx={{
          flex: 1,
          overflowY: 'auto',
          p: 2,
          display: 'flex',
          flexDirection: 'column',
          gap: 2,
        }}
      >
        <Box>
          <Typography sx={{ fontSize: '13px', fontWeight: 600, mb: 0.5 }}>
            {ticket.title}
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            {ticket.description}
          </Typography>
        </Box>

        {/* Human gate: this step waits for a person's approval */}
        {(awaitingApproval || gateNotice) && (
          <Box
            data-testid="inspector-gate"
            sx={{
              p: 1.5,
              borderRadius: '3px',
              bgcolor: 'rgba(197, 134, 192, 0.12)',
              border: '1px solid var(--prism-status-needs-you-fg)',
              display: 'flex',
              flexDirection: 'column',
              gap: 1,
            }}
          >
            {awaitingApproval && (
              <>
                <Typography sx={{ fontSize: '12px', fontWeight: 700, color: 'var(--prism-status-needs-you-fg)' }}>
                  Waiting for your approval
                </Typography>
                <Typography data-testid="inspector-gate-step" sx={{ fontSize: '12px' }}>
                  This slice stopped at the step <strong>{awaitingApproval}</strong>. Approve it to
                  let it continue, or reject it with a note to send it back.
                </Typography>
                <TextField
                  size="small"
                  placeholder="Note (needed when you reject)"
                  value={gateNote}
                  onChange={(e) => setGateNote(e.target.value)}
                  inputProps={{ 'data-testid': 'inspector-gate-note' }}
                  sx={{ '& .MuiInputBase-root': { fontSize: '12px', bgcolor: tokens.panelBg } }}
                />
                <Box sx={{ display: 'flex', gap: 1, justifyContent: 'flex-end' }}>
                  <Button
                    size="small"
                    variant="outlined"
                    color="error"
                    data-testid="inspector-gate-reject"
                    disabled={gateBusy || !onDecideGate}
                    onClick={() => void decideGate(false)}
                    sx={{ height: 28 }}
                  >
                    Reject
                  </Button>
                  <Button
                    size="small"
                    variant="contained"
                    data-testid="inspector-gate-approve"
                    disabled={gateBusy || !onDecideGate}
                    onClick={() => void decideGate(true)}
                    sx={{ height: 28 }}
                  >
                    Approve
                  </Button>
                </Box>
              </>
            )}
            {gateNotice && (
              <Typography
                data-testid="inspector-gate-notice"
                sx={{ fontSize: '12px', color: gateNotice.error ? 'var(--prism-status-error-fg)' : 'var(--prism-status-ok-fg)' }}
              >
                {gateNotice.text}
              </Typography>
            )}
          </Box>
        )}

        {usageWait && (
          <Box
            data-testid="inspector-usage-wait"
            sx={{
              p: 1.5,
              borderRadius: '3px',
              bgcolor: 'rgba(79, 193, 255, 0.10)',
              border: '1px solid var(--prism-status-usage-fg)',
            }}
          >
            <Typography sx={{ fontSize: '12px', fontWeight: 700, color: 'var(--prism-status-usage-fg)' }}>
              Waiting for usage — resumes at {formatResumeTime(usageWait.resume_at_epoch_secs)}
            </Typography>
            <Typography sx={{ fontSize: '12px' }}>
              {usageWait.harness} / {usageWait.model} is out of usage and nothing else is set to
              take over. This slice is not blocked: it continues by itself when usage is back.
            </Typography>
          </Box>
        )}

        {/* Escalation / Blocked Resolution Banner */}
        {showEscalationBanner && (
          <Box
            data-testid="inspector-escalation-banner"
            sx={{
              p: 1.5,
              borderRadius: '3px',
              bgcolor: 'rgba(241, 76, 76, 0.12)',
              border: '1px solid var(--prism-status-error-fg)',
              display: 'flex',
              flexDirection: 'column',
              gap: 1,
            }}
          >
            <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.75 }}>
              <WarningAmberOutlinedIcon sx={{ fontSize: 15, color: 'var(--prism-status-error-fg)' }} />
              <Typography sx={{ fontSize: '12px', fontWeight: 700, color: 'var(--prism-status-error-fg)' }}>
                {escalation?.kind === 'escalate_to_planning'
                  ? `Escalated to planning (${escalation.target_planning_state ?? 'spec_prd'})`
                  : 'Paused — resolution required'}
              </Typography>
            </Box>
            <Typography sx={{ fontSize: '12px', lineHeight: 1.35 }}>
              {escalation?.reason ??
                'Ticket is blocked awaiting user approval or updated specification.'}
            </Typography>
            <TextField
              size="small"
              placeholder="Resolution note or plan update..."
              value={escalationNote}
              onChange={(e) => setEscalationNote(e.target.value)}
              inputProps={{ 'data-testid': 'inspector-escalation-note' }}
              sx={{
                '& .MuiInputBase-root': {
                  fontSize: '12px',
                  bgcolor: tokens.panelBg,
                },
              }}
            />
            {onResolveEscalation && (
              <Button
                variant="contained"
                size="small"
                data-testid="inspector-resolve-escalation-btn"
                disabled={resolving}
                onClick={() => void handleResolveEscalationClick()}
                sx={{ height: 28, alignSelf: 'flex-end' }}
              >
                {resolving ? 'Resuming…' : 'Approve & resume'}
              </Button>
            )}
            {resolveNotice && (
              <Typography
                data-testid="inspector-escalation-requested"
                sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)' }}
              >
                {resolveNotice}
              </Typography>
            )}
          </Box>
        )}

        <Box
          sx={{
            p: 1.5,
            borderRadius: '3px',
            bgcolor: tokens.contentBg,
            border: `1px solid ${tokens.border}`,
            display: 'flex',
            flexDirection: 'column',
            gap: 0.75,
          }}
        >
          <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
            Slice metadata
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Status:{' '}
            <strong data-testid="inspector-status" style={{ color: tokens.textPrimary }}>
              {statusLabel(ticket.status)}
            </strong>
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            State: <strong style={{ color: tokens.textPrimary }}>{ticket.implementation_state}</strong>
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Worktree: <strong style={{ color: tokens.textPrimary }}>{ticket.worktree_branch ?? 'none'}</strong>
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Layers: <strong style={{ color: tokens.textPrimary }}>{ticket.layers_impacted.join(', ')}</strong>
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Built by:{' '}
            <strong data-testid="inspector-assignee" style={{ color: tokens.textPrimary }}>
              {ticket.assignee === 'human' ? 'You' : ticket.model_assignment.model}
            </strong>
          </Typography>
        </Box>

        <TicketDetailSections
          tokens={tokens}
          ticket={ticket}
          boardEntries={boardEntries}
          ticketUsage={ticketUsage}
          ticketRunState={ticketRunState}
          workspaceRoot={workspaceRoot}
          onSubmitTicket={onSubmitTicket}
        />

        {/* Model ownership + rationale + manual override */}
        <Box
          data-testid="inspector-model-section"
          sx={{
            p: 1.5,
            borderRadius: '3px',
            bgcolor: tokens.contentBg,
            border: `1px solid ${tokens.border}`,
            display: 'flex',
            flexDirection: 'column',
            gap: 1.25,
          }}
        >
          <Box
            sx={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              gap: 1,
            }}
          >
            <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
              <SmartToyOutlinedIcon sx={{ fontSize: 15, color: tokens.accent }} />
              <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
                Model ownership
              </Typography>
            </Box>
            {onRefreshModels && (
              <IconButton
                size="small"
                aria-label="Refresh models"
                data-testid="inspector-refresh-models-btn"
                disabled={refreshing}
                onClick={() => void handleRefresh()}
                sx={{ width: 22, height: 22, color: tokens.textMuted }}
              >
                <RefreshOutlinedIcon sx={{ fontSize: 14 }} />
              </IconButton>
            )}
          </Box>

          <Typography
            data-testid="inspector-model-rationale"
            sx={{ fontSize: '12px', color: tokens.textMuted, lineHeight: 1.4 }}
          >
            {ticket.model_assignment.rationale}
          </Typography>

          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Context budget:{' '}
            <strong style={{ color: tokens.textPrimary }}>
              {ticket.model_assignment.context_tokens.toLocaleString()} /{' '}
              {ceiling.toLocaleString()} tokens
            </strong>
          </Typography>

          <Box>
            <Box
              sx={{
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                mb: 0.75,
              }}
            >
              <Typography
                component="label"
                htmlFor="inspector-model-select"
                sx={{
                  display: 'block',
                  fontSize: '12px',
                  color: tokens.textMuted,
                }}
              >
                Manual model override
              </Typography>
              <Typography
                data-testid="inspector-models-status"
                sx={{
                  fontSize: '12px',
                  color: modelsVerified ? 'var(--prism-status-ok-fg)' : tokens.textMuted,
                }}
              >
                {modelsVerified ? 'verified' : 'unverified'}
              </Typography>
            </Box>
            <FormControl fullWidth size="small">
              <Select
                id="inspector-model-select"
                data-testid="inspector-model-override"
                value={ticket.model_assignment.model}
                onChange={(e) => void handleModelChange(String(e.target.value))}
                sx={{
                  height: 28,
                  fontSize: '12px',
                  bgcolor: tokens.panelBg,
                }}
              >
                {!currentModelInPool && (
                  <MenuItem
                    value={ticket.model_assignment.model}
                    disabled
                    sx={{ fontSize: '12px' }}
                  >
                    {ticket.model_assignment.model} (disallowed by policy)
                  </MenuItem>
                )}
                {availableModels.map((model) => {
                  const tiers = aliasesForModel(model);
                  return (
                    <MenuItem key={model} value={model} sx={{ fontSize: '12px' }}>
                      {tiers.length > 0 ? `${model} (${tiers.join(', ')})` : model}
                    </MenuItem>
                  );
                })}
              </Select>
            </FormControl>
            {overrideError && (
              <Typography
                data-testid="inspector-model-error"
                sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)', mt: 0.75 }}
              >
                {overrideError}
              </Typography>
            )}
          </Box>
        </Box>

        {/* Queued Planning Chat */}
        <Box
          data-testid="inspector-planning-chat"
          sx={{
            p: 1.5,
            borderRadius: '3px',
            bgcolor: tokens.contentBg,
            border: `1px solid ${tokens.border}`,
            display: 'flex',
            flexDirection: 'column',
            gap: 1.25,
          }}
        >
          <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
            Queued Planning Chat ({ticketFeedback.length})
          </Typography>

          {ticketFeedback.length === 0 ? (
            <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
              No queued feedback for {ticket.id}. Queue notes here or right-click a Kanban card.
            </Typography>
          ) : (
            <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
              {ticketFeedback.map((item) => (
                <Box
                  key={item.id}
                  data-testid="inspector-feedback-item"
                  sx={{
                    p: 1.25,
                    borderRadius: '2px',
                    bgcolor: tokens.panelBg,
                    border: `1px solid ${tokens.border}`,
                  }}
                >
                  <Typography sx={{ fontSize: '12px', lineHeight: 1.35 }}>
                    {item.message}
                  </Typography>
                  <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 0.5 }}>
                    {item.status} · {item.source}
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
            <TextField
              size="small"
              multiline
              minRows={2}
              placeholder={`Queue planning note for ${ticket.id}...`}
              value={chatInput}
              onChange={(e) => setChatInput(e.target.value)}
              inputProps={{ 'data-testid': 'inspector-chat-input' }}
              sx={{
                '& .MuiInputBase-root': {
                  fontSize: '12px',
                  bgcolor: tokens.panelBg,
                  p: 1,
                },
              }}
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
                  sx={{ height: 28 }}
                >
                  {dispatching
                    ? 'Sending…'
                    : `Send all (${queuedTicketFeedback.length})`}
                </Button>
              )}
              <Button
                type="submit"
                variant="contained"
                size="small"
                data-testid="inspector-chat-submit"
                disabled={!chatInput.trim()}
                endIcon={<SendOutlinedIcon sx={{ fontSize: 14 }} />}
                sx={{ height: 28, ml: 'auto' }}
              >
                Queue note
              </Button>
            </Box>
          </Box>

          {planningError && (
            <Typography sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
              {planningError}
            </Typography>
          )}

          {lastPlanningResponse && (
            <Box
              data-testid="inspector-planning-response"
              sx={{
                p: 1.25,
                borderRadius: '2px',
                bgcolor: tokens.panelBg,
                border: `1px solid ${tokens.accent}`,
              }}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 700, color: tokens.accent }}>
                Planning ({lastPlanningResponse.model})
              </Typography>
              <Typography sx={{ fontSize: '12px', lineHeight: 1.35, mt: 0.5 }}>
                {lastPlanningResponse.summary}
              </Typography>
            </Box>
          )}
        </Box>
      </Box>
    </Box>
  );
};
