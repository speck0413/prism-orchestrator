import { MarkdownView } from '../../markdown/MarkdownView';
import { MarkdownField } from '../../markdown/MarkdownField';
import { plainText } from '../../markdown/plainText';
import React, { useEffect, useMemo, useState } from 'react';
import {
  Box,
  Button,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  Typography,
} from '@mui/material';
import type { Theme } from '@mui/material/styles';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import { listWorkflows } from '../../api/prismClient';
import { STATUS_VAR } from '../../theme/tokens';
import type {
  ActiveStep,
  BoardEntry,
  ControlResult,
  PlanningChatResponse,
  QueuedFeedbackItem,
  ReleaseMilestone,
  RunPhase,
  RunState,
  Ticket,
} from '../../types/prism';
import { modelDisplayName, modelVia } from '../../utils/words';
import { ModelPicker } from '../models/ModelPicker';
import { useModelCatalog } from '../models/useModelCatalog';
import { CardMenu, type CardMenuTarget } from './CardMenu';
import { cardView, columnOf, type ColumnId } from './cardState';
import { TicketCard } from './TicketCard';
import { EmptyState } from '../common/EmptyState';
import { ScopeStrip } from '../scope/ScopeStrip';
import { scopeOfTicket, waitsForScope } from '../scope/scopeModel';
import type { ScopesController } from '../scope/useScopes';
import ViewKanbanOutlinedIcon from '@mui/icons-material/ViewKanbanOutlined';

/** Value of the assignee picker that means "a person does this slice". */
const ASSIGN_ME = '__me__';

/** The steps the dots show when the workflow cannot be read (the default flow). */
const DEFAULT_STEPS = ['make_it_red', 'make_it_green', 'review', 'perform_qa'];

const COLUMNS: { id: ColumnId; label: string; tone: 'waiting' | 'running' | 'needsYou' | 'ok' }[] = [
  { id: 'queued', label: 'To do', tone: 'waiting' },
  { id: 'in_progress', label: 'In progress', tone: 'running' },
  { id: 'awaiting_human', label: 'Waiting for you', tone: 'needsYou' },
  { id: 'in_qa', label: 'Final checks', tone: 'needsYou' },
  { id: 'verified', label: 'Done', tone: 'ok' },
];

interface KanbanBoardProps {
  tickets: Ticket[];
  milestones: ReleaseMilestone[];
  readyTicketIds: string[];
  selectedTicketId: string | null;
  feedbackQueue?: QueuedFeedbackItem[];
  lastPlanningResponse?: PlanningChatResponse | null;
  workspaceRoot?: string;
  /** The AI tool this project runs on: a slice runs there, so only its models can be chosen. */
  projectHarness?: string;
  onSelectTicket: (ticketId: string) => void;
  onQueueFeedback: (ticketId: string, message: string, source: string) => void;
  onSendAllFeedback?: () => Promise<void> | void;
  /** Models a slice can be given to (the workspace's effective model list). */
  availableModels?: string[];
  /** Board entries: split replacements and late rejections are read from them. */
  boardEntries?: BoardEntry[];
  runState?: RunState | null;
  /** Agent steps in flight, and the run's phase, from the run status. */
  working?: ActiveStep[];
  phase?: RunPhase | null;
  /** Seconds since the epoch; moves while the app is open so elapsed times stay current. */
  nowSecs?: number;
  /** Assign a slice to a model, or to the person when `model` is null. */
  onAssignTicket?: (ticketId: string, model: string | null) => Promise<ControlResult>;
  /** "Answer" on a card that needs you. */
  onAnswer?: (ticketId: string) => void;
  onShowInActivity?: (ticketId: string) => void;
  showSuperseded?: boolean;
  onToggleSuperseded?: () => void;
  /** The suggested action when the plan has no tickets. */
  onPlanMore?: () => void;
  /** The project's scopes: the strip above the columns, the filter and the cards' scope chips. */
  scopes?: ScopesController;
  onNewScope?: () => void;
  onEditScope?: (id: string) => void;
}

export const KanbanBoard: React.FC<KanbanBoardProps> = ({
  tickets,
  milestones,
  readyTicketIds,
  selectedTicketId,
  feedbackQueue = [],
  lastPlanningResponse = null,
  workspaceRoot,
  projectHarness,
  onSelectTicket,
  onQueueFeedback,
  onSendAllFeedback,
  onPlanMore,
  boardEntries = [],
  runState = null,
  working = [],
  phase = null,
  nowSecs,
  onAssignTicket,
  onAnswer,
  onShowInActivity,
  showSuperseded: showSupersededProp,
  onToggleSuperseded,
  scopes,
  onNewScope,
  onEditScope,
}) => {
  const [showSupersededLocal, setShowSuperseded] = useState(false);
  const showSuperseded = showSupersededProp ?? showSupersededLocal;
  const [assignNotice, setAssignNotice] = useState<Record<string, { text: string; error: boolean }>>({});
  const [dismissedRejections, setDismissedRejections] = useState<Record<string, boolean>>({});
  const [menu, setMenu] = useState<CardMenuTarget | null>(null);
  const [feedbackDialogTicket, setFeedbackDialogTicket] = useState<Ticket | null>(null);
  const [feedbackDraft, setFeedbackDraft] = useState('');
  const [assignTicket, setAssignTicketDialog] = useState<Ticket | null>(null);
  const [stepOrder, setStepOrder] = useState<string[]>(DEFAULT_STEPS);
  const now = nowSecs ?? Math.floor(Date.now() / 1000);

  // Friendly model names come from the shared model list (the same one every picker offers).
  const { entries: modelEntries } = useModelCatalog(workspaceRoot);

  // The dots follow the project's workflow, one dot per step a ticket goes through.
  useEffect(() => {
    let live = true;
    void listWorkflows(workspaceRoot)
      .then((listing) => {
        const used = listing.workflows.find((w) => w.id === (listing.applied ?? listing.default_id));
        const steps = (used?.steps ?? []).filter((s) => !s.milestone && !s.repair).map((s) => s.id);
        if (live && steps.length > 0) setStepOrder(steps);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [workspaceRoot]);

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
      setAssignTicketDialog(null);
    } catch (err) {
      setAssignNotice((prev) => ({
        ...prev,
        [ticket.id]: { text: err instanceof Error ? err.message : String(err), error: true },
      }));
    }
  };

  const queuedNotes = feedbackQueue.filter((item) => item.status === 'queued').length;
  const readySet = new Set(readyTicketIds);
  const scopeList = scopes?.scopes ?? [];
  const hasScopes = scopeList.length > 0;
  const shownScopeId = hasScopes ? (scopes?.shown ?? null) : null;
  // The board shows one scope's tickets, or all of them; `tickets` below still holds every ticket
  // so a card can say what it waits for.
  const visibleTickets = shownScopeId ? tickets.filter((t) => t.scope === shownScopeId) : tickets;
  const milestoneById = new Map(milestones.map((m) => [m.id, m]));
  const ticketById = new Map(tickets.map((t) => [t.id, t]));

  const submitFeedback = () => {
    if (!feedbackDialogTicket || !feedbackDraft.trim()) return;
    onQueueFeedback(feedbackDialogTicket.id, feedbackDraft.trim(), 'kanban_context_menu');
    onSelectTicket(feedbackDialogTicket.id);
    setFeedbackDialogTicket(null);
    setFeedbackDraft('');
  };

  const openMenu = (ticketId: string, anchor: HTMLElement | null, at?: { x: number; y: number }) =>
    setMenu({ ticketId, anchor, at });

  if (tickets.length === 0) {
    return (
      <Box data-testid="view-kanban" sx={{ height: '100%', display: 'flex', flexDirection: 'column' }}>
        <EmptyState
          testId="board-no-plan"
          icon={<ViewKanbanOutlinedIcon />}
          title="There is no plan yet"
          sentence="The board fills with tickets once PRISM has planned the work."
          primary={onPlanMore ? { label: 'Add features', onClick: onPlanMore } : undefined}
        />
      </Box>
    );
  }

  return (
    <Box
      data-testid="view-kanban"
      sx={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        overflow: 'hidden',
        p: 3,
        pb: 0,
        gap: 2,
        minWidth: 0,
      }}
    >
      {lastPlanningResponse && (
        <Typography
          data-testid="kanban-feedback-dispatch-banner"
          title={plainText(lastPlanningResponse.summary)}
          sx={{
            flexShrink: 0,
            fontSize: '12px',
            color: STATUS_VAR.ok.fg,
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
          }}
        >
          <MarkdownView source={lastPlanningResponse.summary} variant="inline" />
        </Typography>
      )}

      {scopes && hasScopes && (
        <ScopeStrip scopes={scopes} tickets={tickets} onNew={onNewScope ?? (() => undefined)} onEdit={onEditScope ?? (() => undefined)} />
      )}

      {supersededTickets.length > 0 && (
        <Box
          data-testid="kanban-superseded"
          sx={(t: Theme) => ({
            flexShrink: 0,
            border: `1px dashed ${t.prism.border.strong}`,
            borderRadius: `${t.prism.radius.card}px`,
            px: 1.5,
            py: 0.5,
            fontSize: '12px',
          })}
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
              color: 'text.secondary',
              cursor: 'pointer',
              fontSize: '12px',
              p: 0,
            }}
          >
            {showSuperseded ? '▾' : '▸'} {supersededTickets.length} ticket
            {supersededTickets.length === 1 ? '' : 's'} replaced by the planner
          </Box>
          {showSuperseded &&
            supersededTickets.map((ticket) => {
              const replacements = replacementIds(ticket.id);
              return (
                <Box
                  key={ticket.id}
                  data-testid={`kanban-superseded-${ticket.id}`}
                  data-state="replaced"
                  sx={{ display: 'flex', alignItems: 'center', gap: 1, mt: 0.5, flexWrap: 'wrap' }}
                >
                  <span style={{ textDecoration: 'line-through' }}>
                    {ticket.id} — {ticket.title}
                  </span>
                  <span>
                    {replacements.length === 0 ? 'Replaced (replacements not recorded)' : 'Replaced by'}
                  </span>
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
                        color: 'var(--prism-accent-fg)',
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
        data-testid="kanban-columns"
        sx={{
          flex: 1,
          minHeight: 0,
          display: 'flex',
          gap: 1.5,
          overflowX: 'auto',
          pb: 3,
        }}
      >
        {COLUMNS.map((col) => {
          const colTickets = visibleTickets.filter((t) => columnOf(t.status) === col.id);
          const empty = colTickets.length === 0;
          const accent = STATUS_VAR[col.tone];
          return (
            <Box
              component="section"
              key={col.id}
              data-testid={`kanban-column-${col.id}`}
              data-empty={empty}
              aria-label={`${col.label}, ${empty ? 'empty' : colTickets.length}`}
              title={empty ? `${col.label}: nothing here` : undefined}
              sx={(t: Theme) => ({
                display: 'flex',
                flexDirection: 'column',
                gap: 1,
                minHeight: 0,
                bgcolor: t.prism.surface.sunken,
                borderRadius: `${t.prism.radius.panel}px`,
                p: empty ? '10px 0' : 1,
                boxSizing: 'border-box',
                ...(empty
                  ? { flex: '0 0 44px', minWidth: 44, alignItems: 'center' }
                  : { flex: '1 1 0', minWidth: 160 }),
              })}
            >
              <Box
                data-testid={`kanban-column-header-${col.id}`}
                sx={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 1,
                  px: empty ? 0 : 0.5,
                  flexShrink: 0,
                  fontSize: '12px',
                  fontWeight: empty ? 500 : 600,
                  color: empty
                    ? 'text.secondary'
                    : col.id === 'awaiting_human'
                      ? accent.fg
                      : 'text.primary',
                  ...(empty ? { writingMode: 'vertical-rl' } : {}),
                }}
              >
                {col.id === 'awaiting_human' && !empty && <PersonOutlineIcon sx={{ fontSize: 15 }} aria-hidden />}
                <span>{col.label}</span>
                <Box
                  component="span"
                  data-testid={`kanban-column-count-${col.id}`}
                  sx={{ ml: empty ? 0 : 'auto', color: 'text.secondary', fontWeight: 500 }}
                >
                  {colTickets.length}
                </Box>
              </Box>

              {!empty && (
                <Box
                  sx={{
                    flex: 1,
                    minHeight: 0,
                    overflowY: 'auto',
                    display: 'flex',
                    flexDirection: 'column',
                    gap: 1,
                    p: '2px',
                  }}
                >
                  {colTickets.map((ticket) => {
                    const view = cardView({
                      ticket,
                      tickets,
                      runState,
                      working,
                      phase,
                      ready: readySet.has(ticket.id),
                      nowSecs: now,
                      scopeOff: waitsForScope(ticket, scopeList) !== undefined,
                    });
                    const cardScope = scopeOfTicket(ticket, scopeList);
                    const rejection = rejectionOf.get(ticket.id);
                    const milestone = ticket.milestone_id ? milestoneById.get(ticket.milestone_id) : undefined;
                    return (
                      <TicketCard
                        key={ticket.id}
                        ticket={ticket}
                        view={view}
                        selected={selectedTicketId === ticket.id}
                        modelName={modelDisplayName(ticket.model_assignment.model, modelEntries)}
                        modelVia={modelVia(ticket.model_assignment.model, modelEntries)}
                        milestoneVersion={milestone?.version}
                        scope={
                          cardScope && shownScopeId === null
                            ? { name: cardScope.display_name, off: cardScope.enabled === false }
                            : null
                        }
                        stepOrder={stepOrder}
                        notice={assignNotice[ticket.id]?.error ? null : assignNotice[ticket.id]}
                        error={
                          rejection && !dismissedRejections[rejection.id]
                            ? {
                                text: rejection.body,
                                onDismiss: () =>
                                  setDismissedRejections((prev) => ({ ...prev, [rejection.id]: true })),
                              }
                            : null
                        }
                        onSelect={() => onSelectTicket(ticket.id)}
                        onAnswer={() => (onAnswer ?? onSelectTicket)(ticket.id)}
                        onMenu={(anchor, at) => openMenu(ticket.id, anchor, at)}
                      />
                    );
                  })}
                </Box>
              )}
            </Box>
          );
        })}
      </Box>

      <CardMenu
        target={menu}
        onClose={() => setMenu(null)}
        onOpenDetails={onSelectTicket}
        onAddNote={(id) => {
          setFeedbackDialogTicket(ticketById.get(id) ?? null);
          setFeedbackDraft('');
        }}
        onChangeModel={onAssignTicket ? (id) => setAssignTicketDialog(ticketById.get(id) ?? null) : undefined}
        onShowInActivity={onShowInActivity}
        queuedNotes={queuedNotes}
        onSendNotes={onSendAllFeedback ? () => void onSendAllFeedback() : undefined}
      />

      <Dialog
        open={feedbackDialogTicket !== null}
        onClose={() => setFeedbackDialogTicket(null)}
        maxWidth="xs"
        fullWidth
      >
        <DialogTitle>Add a note for the planner — {feedbackDialogTicket?.id}</DialogTitle>
        <DialogContent>
          <Typography sx={{ fontSize: '12px', color: 'text.secondary', mb: 1.5 }}>
            {feedbackDialogTicket?.title}
          </Typography>
          <MarkdownField
            autoFocus
            testId="kanban-feedback-input"
            placeholder="What should the planner know about this ticket?"
            value={feedbackDraft}
            onChange={setFeedbackDraft}
            onSubmit={submitFeedback}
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
            Add note
          </Button>
        </DialogActions>
      </Dialog>

      <Dialog open={assignTicket !== null} onClose={() => setAssignTicketDialog(null)} maxWidth="xs" fullWidth>
        <DialogTitle>Who builds {assignTicket?.id}?</DialogTitle>
        <DialogContent>
          {assignTicket && (
            <AssignPicker
              ticket={assignTicket}
              workspaceRoot={workspaceRoot}
              projectHarness={projectHarness}
              notice={assignNotice[assignTicket.id]}
              onChange={(value) => void handleAssign(assignTicket, value)}
            />
          )}
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setAssignTicketDialog(null)}>Close</Button>
        </DialogActions>
      </Dialog>
    </Box>
  );
};

const AssignPicker: React.FC<{
  ticket: Ticket;
  workspaceRoot?: string;
  projectHarness?: string;
  notice?: { text: string; error: boolean };
  onChange: (value: string) => void;
}> = ({ ticket, workspaceRoot, projectHarness, notice, onChange }) => {
  const isHuman = ticket.assignee === 'human';
  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
      <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>{ticket.title}</Typography>
      <Box sx={{ display: 'flex', gap: 1, alignItems: 'center' }}>
        <Button
          size="small"
          variant={isHuman ? 'contained' : 'outlined'}
          aria-pressed={isHuman}
          data-testid={`kanban-assign-me-${ticket.id}`}
          disabled={ticket.status === 'verified'}
          onClick={() => onChange(ASSIGN_ME)}
        >
          Me
        </Button>
        <Box sx={{ flex: 1, minWidth: 0 }}>
          <ModelPicker
            testId={`kanban-assignee-${ticket.id}`}
            label={`Who builds ${ticket.id}`}
            value={ticket.model_assignment.model}
            workspaceRoot={workspaceRoot}
            lockHarness={projectHarness}
            disabled={ticket.status === 'verified'}
            onChange={(choice) => onChange(choice.model)}
          />
        </Box>
      </Box>
      {notice?.text && (
        <Typography
          data-testid={`kanban-assign-notice-${ticket.id}`}
          sx={{ fontSize: '12px', color: notice.error ? STATUS_VAR.error.fg : STATUS_VAR.ok.fg }}
        >
          {notice.text}
        </Typography>
      )}
    </Box>
  );
};
