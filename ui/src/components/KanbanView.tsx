import React, { useMemo, useState } from 'react';
import {
  Box,
  Button,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  Menu,
  MenuItem,
  TextField,
  Tooltip,
  Typography,
} from '@mui/material';
import SmartToyOutlinedIcon from '@mui/icons-material/SmartToyOutlined';
import ChatBubbleOutlineIcon from '@mui/icons-material/ChatBubbleOutline';
import SendOutlinedIcon from '@mui/icons-material/SendOutlined';
import type { FacetTokens } from '../theme/facetTheme';
import { formatResumeTime } from '../utils/format';
import type {
  BoardEntry,
  ControlResult,
  PlanningChatResponse,
  QueuedFeedbackItem,
  ReleaseMilestone,
  RunState,
  Ticket,
  TicketStatus,
} from '../types/prism';

/** Value of the assignee picker that means "a person does this slice". */
const ASSIGN_ME = '__me__';

interface KanbanViewProps {
  tokens: FacetTokens;
  tickets: Ticket[];
  milestones: ReleaseMilestone[];
  readyTicketIds: string[];
  selectedTicketId: string | null;
  feedbackQueue?: QueuedFeedbackItem[];
  lastPlanningResponse?: PlanningChatResponse | null;
  onSelectTicket: (ticketId: string) => void;
  onQueueFeedback: (ticketId: string, message: string, source: string) => void;
  onSendAllFeedback?: () => Promise<void> | void;
  /** Models a slice can be given to (the workspace's effective model list). */
  availableModels?: string[];
  /** Board entries: split replacements and late rejections are read from them. */
  boardEntries?: BoardEntry[];
  runState?: RunState | null;
  /** Assign a slice to a model, or to the person when `model` is null. */
  onAssignTicket?: (ticketId: string, model: string | null) => Promise<ControlResult>;
  /** When set, the ribbon owns the "replaced tickets" toggle. */
  showSuperseded?: boolean;
  onToggleSuperseded?: () => void;
}

const COLUMNS: { status: TicketStatus; label: string; accent: string }[] = [
  { status: 'queued', label: 'Queued', accent: 'var(--prism-status-waiting-fg)' },
  { status: 'in_progress', label: 'In progress', accent: 'var(--prism-status-running-fg)' },
  // A slice a person builds: its own column, never mixed up with a problem.
  { status: 'awaiting_human', label: 'Waiting for you', accent: 'var(--prism-status-needs-you-fg)' },
  { status: 'in_qa', label: 'In QA', accent: 'var(--prism-status-needs-you-fg)' },
  { status: 'verified', label: 'Verified', accent: 'var(--prism-status-ok-fg)' },
  { status: 'blocked', label: 'Blocked', accent: 'var(--prism-status-error-fg)' },
];

export const KanbanView: React.FC<KanbanViewProps> = ({
  tokens,
  tickets,
  milestones,
  readyTicketIds,
  selectedTicketId,
  feedbackQueue = [],
  lastPlanningResponse = null,
  onSelectTicket,
  onQueueFeedback,
  onSendAllFeedback,
  availableModels = [],
  boardEntries = [],
  runState = null,
  onAssignTicket,
  showSuperseded: showSupersededProp,
  onToggleSuperseded,
}) => {
  const [showSupersededLocal, setShowSuperseded] = useState(false);
  const showSuperseded = showSupersededProp ?? showSupersededLocal;
  const [assignNotice, setAssignNotice] = useState<
    Record<string, { text: string; error: boolean }>
  >({});
  const [dismissedRejections, setDismissedRejections] = useState<Record<string, boolean>>({});

  // The ticket list is whatever the DAG holds right now: tickets appear, are replaced and change
  // dependencies while a run is active, so nothing here is cached between renders.
  const supersededTickets = tickets.filter((t) => t.status === 'superseded');

  const replacementsOf = useMemo(() => {
    const map = new Map<string, string[]>();
    for (const entry of boardEntries) {
      const list = entry.metadata?.replacements;
      if (entry.kind === 'plan_change' && Array.isArray(list)) {
        map.set(
          entry.subject,
          list.filter((v): v is string => typeof v === 'string'),
        );
      }
    }
    return map;
  }, [boardEntries]);

  const replacementIds = (ticketId: string): string[] => {
    const fromBoard = replacementsOf.get(ticketId);
    if (fromBoard && fromBoard.length > 0) return fromBoard;
    const note = runState?.tickets[ticketId]?.escalation?.resolution_note ?? '';
    const match = /Superseded by (.+)$/.exec(note);
    return match ? match[1].split(',').map((s) => s.trim()).filter(Boolean) : [];
  };

  // A request refused by the active run arrives later, as a board entry on the ticket.
  const rejectionOf = useMemo(() => {
    const map = new Map<string, BoardEntry>();
    for (const entry of boardEntries) {
      if (entry.author_role !== 'orchestrator') continue;
      if (entry.metadata?.outcome === 'rejected') {
        map.set(entry.subject, entry);
      } else if (entry.kind === 'decision' || entry.kind === 'comment') {
        // A newer orchestrator note about the ticket supersedes the rejection.
        map.delete(entry.subject);
      }
    }
    return map;
  }, [boardEntries]);

  const handleAssign = async (ticket: Ticket, value: string) => {
    if (!onAssignTicket) return;
    try {
      const result = await onAssignTicket(ticket.id, value === ASSIGN_ME ? null : value);
      setAssignNotice((prev) => ({
        ...prev,
        [ticket.id]: { text: result.applied ? '' : 'Requested…', error: false },
      }));
    } catch (err) {
      setAssignNotice((prev) => ({
        ...prev,
        [ticket.id]: { text: err instanceof Error ? err.message : String(err), error: true },
      }));
    }
  };
  const [sendingAll, setSendingAll] = useState(false);
  const queuedFeedbackCount = feedbackQueue.filter(
    (item) => item.status === 'queued',
  ).length;
  const [contextMenu, setContextMenu] = useState<{
    mouseX: number;
    mouseY: number;
    ticket: Ticket;
  } | null>(null);
  const [feedbackDialogTicket, setFeedbackDialogTicket] =
    useState<Ticket | null>(null);
  const [feedbackDraft, setFeedbackDraft] = useState('');

  const readySet = new Set(readyTicketIds);
  const milestoneById = new Map(milestones.map((m) => [m.id, m]));

  const handleCardContextMenu = (e: React.MouseEvent, ticket: Ticket) => {
    e.preventDefault();
    setContextMenu({
      mouseX: e.clientX + 2,
      mouseY: e.clientY - 4,
      ticket,
    });
  };

  const openFeedbackComposer = (ticket: Ticket) => {
    setContextMenu(null);
    setFeedbackDialogTicket(ticket);
    setFeedbackDraft('');
  };

  const submitFeedback = () => {
    if (!feedbackDialogTicket || !feedbackDraft.trim()) return;
    onQueueFeedback(
      feedbackDialogTicket.id,
      feedbackDraft.trim(),
      'kanban_context_menu',
    );
    onSelectTicket(feedbackDialogTicket.id);
    setFeedbackDialogTicket(null);
    setFeedbackDraft('');
  };

  return (
    <Box
      data-testid="view-kanban"
      sx={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        overflow: 'hidden',
        p: 3,
        gap: 2,
      }}
    >
      <Box
        sx={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 2,
          flexShrink: 0,
        }}
      >
        <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>
          Vertical Slice Kanban
        </Typography>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
          {lastPlanningResponse && (
            <Typography
              data-testid="kanban-feedback-dispatch-banner"
              title={lastPlanningResponse.summary}
              sx={{
                fontSize: '12px',
                color: 'var(--prism-status-ok-fg)',
                maxWidth: 380,
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap',
              }}
            >
              {lastPlanningResponse.summary}
            </Typography>
          )}
          {onSendAllFeedback && queuedFeedbackCount > 0 && (
            <Button
              variant="contained"
              size="small"
              data-testid="kanban-send-all-feedback-btn"
              disabled={sendingAll}
              endIcon={<SendOutlinedIcon sx={{ fontSize: 13 }} />}
              onClick={async () => {
                setSendingAll(true);
                try {
                  await onSendAllFeedback();
                } finally {
                  setSendingAll(false);
                }
              }}
              sx={{ height: 26, fontSize: '12px' }}
            >
              {sendingAll
                ? 'Sending…'
                : `Send All Feedback (${queuedFeedbackCount})`}
            </Button>
          )}
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Hover a model badge for selection rationale · Right-click any card to queue feedback
          </Typography>
        </Box>
      </Box>

      {supersededTickets.length > 0 && (
        <Box
          data-testid="kanban-superseded"
          sx={{
            flexShrink: 0,
            border: `1px dashed ${tokens.border}`,
            borderRadius: '3px',
            px: 1.5,
            py: 0.5,
            fontSize: '12px',
          }}
        >
          <Box
            component="button"
            type="button"
            data-testid="kanban-superseded-toggle"
            aria-expanded={showSuperseded}
            onClick={() => (onToggleSuperseded ? onToggleSuperseded() : setShowSuperseded((prev) => !prev))}
            sx={{
              border: 'none',
              bgcolor: 'transparent',
              color: tokens.textMuted,
              cursor: 'pointer',
              fontSize: '12px',
              p: 0,
            }}
          >
            {showSuperseded ? '▾' : '▸'} {supersededTickets.length} slice
            {supersededTickets.length === 1 ? '' : 's'} replaced by the planner
          </Box>
          {showSuperseded &&
            supersededTickets.map((ticket) => {
              const replacements = replacementIds(ticket.id);
              return (
                <Box
                  key={ticket.id}
                  data-testid={`kanban-superseded-${ticket.id}`}
                  sx={{ display: 'flex', alignItems: 'center', gap: 1, mt: 0.5, flexWrap: 'wrap' }}
                >
                  <span
                    style={{
                      padding: '0 6px',
                      borderRadius: 2,
                      border: `1px solid ${tokens.border}`,
                      color: tokens.textMuted,
                    }}
                  >
                    Replaced
                  </span>
                  <span style={{ textDecoration: 'line-through', color: tokens.textMuted }}>
                    {ticket.id} — {ticket.title}
                  </span>
                  <span style={{ color: tokens.textMuted }}>→</span>
                  {replacements.length === 0 && (
                    <span style={{ color: tokens.textMuted }}>replacements not recorded</span>
                  )}
                  {replacements.map((id) => (
                    <Box
                      key={id}
                      component="button"
                      type="button"
                      data-testid={`kanban-replacement-${ticket.id}-${id}`}
                      onClick={() => onSelectTicket(id)}
                      sx={{
                        border: 'none',
                        bgcolor: 'transparent',
                        color: tokens.focusRing,
                        cursor: 'pointer',
                        textDecoration: 'underline',
                        fontSize: '12px',
                        p: 0,
                      }}
                    >
                      {id}
                    </Box>
                  ))}
                </Box>
              );
            })}
        </Box>
      )}

      <Box
        sx={{
          flex: 1,
          minHeight: 0,
          display: 'grid',
          gridTemplateColumns: `repeat(${COLUMNS.length}, minmax(164px, 1fr))`,
          gap: 2,
          overflowX: 'auto',
        }}
      >
        {COLUMNS.map((col) => {
          const colTickets = tickets.filter((t) => t.status === col.status);
          return (
            <Box
              key={col.status}
              data-testid={`kanban-column-${col.status}`}
              sx={{
                display: 'flex',
                flexDirection: 'column',
                minHeight: 0,
                bgcolor: tokens.panelBg,
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
                overflow: 'hidden',
              }}
            >
              <Box
                sx={{
                  height: 28,
                  px: 2,
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  borderBottom: `1px solid ${tokens.border}`,
                  borderTop: `2px solid ${col.accent}`,
                  flexShrink: 0,
                }}
              >
                <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
                  {col.label}
                </Typography>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  {colTickets.length}
                </Typography>
              </Box>

              <Box
                sx={{
                  flex: 1,
                  overflowY: 'auto',
                  p: 1.5,
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 1.5,
                }}
              >
                {colTickets.map((ticket) => {
                  const isSelected = selectedTicketId === ticket.id;
                  const milestone = ticket.milestone_id
                    ? milestoneById.get(ticket.milestone_id)
                    : undefined;
                  const isReady = readySet.has(ticket.id);

                  return (
                    <Box
                      key={ticket.id}
                      role="button"
                      tabIndex={0}
                      data-testid={`kanban-card-${ticket.id}`}
                      aria-pressed={isSelected}
                      onClick={() => onSelectTicket(ticket.id)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault();
                          onSelectTicket(ticket.id);
                        }
                      }}
                      onContextMenu={(e) => handleCardContextMenu(e, ticket)}
                      sx={{
                        p: 2,
                        borderRadius: '3px',
                        border: `1px solid ${
                          isSelected ? tokens.focusRing : tokens.border
                        }`,
                        bgcolor: isSelected ? tokens.selectionBg : tokens.contentBg,
                        color: isSelected ? tokens.selectionFg : tokens.textPrimary,
                        cursor: 'pointer',
                        display: 'flex',
                        flexDirection: 'column',
                        gap: 1.25,
                        '&:hover': {
                          borderColor: tokens.accent,
                        },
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
                        <Typography
                          sx={{
                            fontSize: '12px',
                            fontWeight: 700,
                            color: isSelected ? tokens.selectionFg : tokens.accent,
                          }}
                        >
                          {ticket.id}
                        </Typography>
                        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
                          {isReady && (
                            <Box
                              sx={{
                                px: 1,
                                height: 18,
                                lineHeight: '18px',
                                fontSize: '12px',
                                borderRadius: '2px',
                                bgcolor: 'var(--prism-status-ok-solid)',
                                color: 'var(--prism-status-ok-on-solid)',
                              }}
                            >
                              Ready
                            </Box>
                          )}
                          {milestone && (
                            <Typography
                              sx={{
                                fontSize: '12px',
                                color: isSelected
                                  ? tokens.selectionFg
                                  : tokens.textMuted,
                              }}
                            >
                              {milestone.version}
                            </Typography>
                          )}
                        </Box>
                      </Box>

                      <Typography
                        sx={{
                          fontSize: '12px',
                          fontWeight: 500,
                          lineHeight: 1.35,
                          color: 'inherit',
                        }}
                      >
                        {ticket.title}
                      </Typography>

                      {/* Model badge with hover rationale */}
                      <Tooltip
                        arrow
                        placement="top"
                        title={
                          <Box sx={{ maxWidth: 260 }}>
                            <Typography sx={{ fontSize: '12px', fontWeight: 600, mb: 0.5 }}>
                              {ticket.model_assignment.model}
                              {ticket.model_assignment.user_override
                                ? ' (User override)'
                                : ' (Auto-selected)'}
                            </Typography>
                            <Typography sx={{ fontSize: '12px' }}>
                              {ticket.model_assignment.rationale}
                            </Typography>
                            <Typography
                              sx={{ fontSize: '12px', opacity: 0.8, mt: 0.5 }}
                            >
                              Context: {ticket.model_assignment.context_tokens.toLocaleString()} tokens
                            </Typography>
                          </Box>
                        }
                      >
                        <Box
                          data-testid={`model-badge-${ticket.id}`}
                          sx={{
                            display: 'inline-flex',
                            alignItems: 'center',
                            gap: 0.75,
                            alignSelf: 'flex-start',
                            px: 1.5,
                            height: 20,
                            borderRadius: '2px',
                            bgcolor: isSelected
                              ? 'rgba(255,255,255,0.16)'
                              : tokens.chipBg,
                            border: `1px solid ${tokens.border}`,
                            fontSize: '12px',
                          }}
                        >
                          <SmartToyOutlinedIcon sx={{ fontSize: 13 }} />
                          <span>{ticket.model_assignment.model}</span>
                          {ticket.model_assignment.user_override && (
                            <span title="Manually overridden">*</span>
                          )}
                        </Box>
                      </Tooltip>

                      {(() => {
                        const ts = runState?.tickets[ticket.id];
                        if (ts?.waiting_for_usage && !['verified', 'superseded', 'blocked'].includes(ticket.status)) {
                          return (
                            <span
                              data-testid={`kanban-usage-wait-${ticket.id}`}
                              title={`${ts.waiting_for_usage.harness} / ${ts.waiting_for_usage.model} is out of usage`}
                              style={{
                                alignSelf: 'flex-start',
                                fontSize: 12,
                                padding: '1px 6px',
                                borderRadius: 2,
                                border: '1px solid var(--prism-status-usage-fg)',
                                color: 'var(--prism-status-usage-fg)',
                              }}
                            >
                              Waiting for usage — resumes at{' '}
                              {formatResumeTime(ts.waiting_for_usage.resume_at_epoch_secs)}
                            </span>
                          );
                        }
                        if (ts?.awaiting_approval && ticket.status === 'awaiting_human') {
                          return (
                            <span
                              data-testid={`kanban-awaiting-approval-${ticket.id}`}
                              style={{
                                alignSelf: 'flex-start',
                                fontSize: 12,
                                padding: '1px 6px',
                                borderRadius: 2,
                                border: '1px solid var(--prism-status-needs-you-fg)',
                                color: 'var(--prism-status-needs-you-fg)',
                              }}
                            >
                              Waiting for your approval
                            </span>
                          );
                        }
                        return null;
                      })()}
                      {onAssignTicket && (() => {
                        const isHuman = ticket.assignee === 'human';
                        const current = isHuman ? ASSIGN_ME : ticket.model_assignment.model;
                        const options = availableModels.includes(ticket.model_assignment.model)
                          ? availableModels
                          : [ticket.model_assignment.model, ...availableModels];
                        const notice = assignNotice[ticket.id];
                        const rejection = rejectionOf.get(ticket.id);
                        return (
                          <Box
                            onClick={(e) => e.stopPropagation()}
                            onKeyDown={(e) => e.stopPropagation()}
                            sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}
                          >
                            <label style={{ fontSize: 12, color: 'inherit', opacity: 0.85 }}>
                              Who builds it{' '}
                              <select
className="prism-select"
                                data-testid={`kanban-assignee-${ticket.id}`}
                                aria-label={`Who builds ${ticket.id}`}
                                value={current}
                                disabled={ticket.status === 'verified'}
                                onChange={(e) => void handleAssign(ticket, e.target.value)}
                                style={{
                                  maxWidth: '100%',
                                  height: 22,
                                  fontSize: 12,
                                  backgroundColor: tokens.panelBg,
                                  color: tokens.textPrimary,
                                  border: `1px solid ${tokens.border}`,
                                  borderRadius: 2,
                                }}
                              >
                                <option value={ASSIGN_ME}>Me</option>
                                {options.map((model) => (
                                  <option key={model} value={model}>
                                    {model}
                                  </option>
                                ))}
                              </select>
                            </label>
                            {notice && notice.text && (
                              <span
                                data-testid={`kanban-assign-notice-${ticket.id}`}
                                style={{ fontSize: 12, color: notice.error ? 'var(--prism-status-error-fg)' : 'var(--prism-status-ok-fg)' }}
                              >
                                {notice.text}
                              </span>
                            )}
                            {rejection && !dismissedRejections[rejection.id] && (
                              <span
                                data-testid={`kanban-card-error-${ticket.id}`}
                                role="alert"
                                style={{
                                  fontSize: 12,
                                  color: 'var(--prism-status-error-fg)',
                                  border: '1px solid var(--prism-status-error-fg)',
                                  borderRadius: 2,
                                  padding: '2px 4px',
                                }}
                              >
                                {rejection.body}{' '}
                                <button
                                  type="button"
                                  data-testid={`kanban-card-error-dismiss-${ticket.id}`}
                                  onClick={() =>
                                    setDismissedRejections((prev) => ({
                                      ...prev,
                                      [rejection.id]: true,
                                    }))
                                  }
                                  style={{
                                    border: 'none',
                                    background: 'transparent',
                                    color: 'inherit',
                                    textDecoration: 'underline',
                                    cursor: 'pointer',
                                    fontSize: 12,
                                    padding: 0,
                                  }}
                                >
                                  Dismiss
                                </button>
                              </span>
                            )}
                          </Box>
                        );
                      })()}
                    </Box>
                  );
                })}
              </Box>
            </Box>
          );
        })}
      </Box>

      {/* Right-click context menu for feedback queueing */}
      <Menu
        open={contextMenu !== null}
        onClose={() => setContextMenu(null)}
        anchorReference="anchorPosition"
        anchorPosition={
          contextMenu
            ? { top: contextMenu.mouseY, left: contextMenu.mouseX }
            : undefined
        }
        PaperProps={{
          sx: { minWidth: 200 },
        }}
      >
        <MenuItem
          data-testid="kanban-context-queue-feedback"
          onClick={() => contextMenu && openFeedbackComposer(contextMenu.ticket)}
          sx={{ fontSize: '12px', gap: 1.5, minHeight: 28 }}
        >
          <ChatBubbleOutlineIcon sx={{ fontSize: 14 }} />
          Queue feedback for {contextMenu?.ticket.id}
        </MenuItem>
        <MenuItem
          onClick={() => {
            if (contextMenu) {
              onSelectTicket(contextMenu.ticket.id);
            }
            setContextMenu(null);
          }}
          sx={{ fontSize: '12px', minHeight: 28 }}
        >
          Inspect {contextMenu?.ticket.id} in right panel
        </MenuItem>
      </Menu>

      {/* Feedback queueing dialog */}
      <Dialog
        open={feedbackDialogTicket !== null}
        onClose={() => setFeedbackDialogTicket(null)}
        maxWidth="xs"
        fullWidth
      >
        <DialogTitle>
          Queue planning feedback — {feedbackDialogTicket?.id}
        </DialogTitle>
        <DialogContent>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mb: 1.5 }}>
            {feedbackDialogTicket?.title}
          </Typography>
          <TextField
            autoFocus
            fullWidth
            multiline
            minRows={2}
            size="small"
            inputProps={{ 'data-testid': 'kanban-feedback-input' }}
            placeholder="Describe feedback to queue for Planning Chat..."
            value={feedbackDraft}
            onChange={(e) => setFeedbackDraft(e.target.value)}
          />
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setFeedbackDialogTicket(null)}>Cancel</Button>
          <Button
            variant="contained"
            data-testid="kanban-feedback-submit"
            disabled={!feedbackDraft.trim()}
            onClick={submitFeedback}
          >
            Queue feedback
          </Button>
        </DialogActions>
      </Dialog>
    </Box>
  );
};
