// What a ticket card says, worked out from the ticket and the run (design spec C3). A pure
// function so every state can be checked without a browser. Priority, first match wins: replaced,
// done, stuck, needs you, waiting for usage, active, paused, idle.
import type { ActiveStep, RunPhase, RunState, Ticket, TicketStatus } from '../../types/prism';
import { formatCost, formatResumeTime } from '../../utils/format';
import { formatElapsed, sentence, stepWords } from '../../utils/words';
import { SCOPE_OFF_WORDS } from '../scope/scopeModel';

export type CardState = 'idle' | 'active' | 'needs' | 'failed' | 'usage' | 'paused' | 'done' | 'replaced';

export type ColumnId = 'queued' | 'in_progress' | 'awaiting_human' | 'in_qa' | 'verified';

export interface CardInput {
  ticket: Ticket;
  /** Every ticket, to say what an idle ticket waits for. */
  tickets: Ticket[];
  runState: RunState | null;
  working: ActiveStep[];
  phase: RunPhase | null;
  ready: boolean;
  nowSecs: number;
  /** Its scope is switched off: a queued ticket waits for it to be switched on again. */
  scopeOff?: boolean;
}

export interface CardView {
  state: CardState;
  /** Step line: icon is chosen by `state`; this is the words. */
  line: string | null;
  /** The word the card is known by when read aloud: "Needs you", "Writing code". */
  spoken: string;
  /** Chip text: "Ready", "After T07", "resumes 4:33 PM", the elapsed time. */
  idleChip: { text: string; tone: 'ok' | 'wait'; kind?: 'scope' } | null;
  usageChip: string | null;
  elapsed: string | null;
  /** The step id the dots point at. */
  stepId: string | null;
  /** Needs you / stuck: the card offers "Answer". */
  answerable: boolean;
}

/** Which column a ticket lives in: "blocked" is part of "Waiting for you". */
export function columnOf(status: TicketStatus): ColumnId | null {
  switch (status) {
    case 'queued':
      return 'queued';
    case 'in_progress':
      return 'in_progress';
    case 'awaiting_human':
    case 'blocked':
      return 'awaiting_human';
    case 'in_qa':
      return 'in_qa';
    case 'verified':
      return 'verified';
    default:
      return null;
  }
}

/** One sentence for why a stuck ticket stopped, kept short for a card. */
function shortReason(text: string): string {
  const first = text.split(/(?<=[.!?])\s/)[0] ?? text;
  const trimmed = first.replace(/\.$/, '');
  return trimmed.length > 70 ? `${trimmed.slice(0, 67).trimEnd()}…` : trimmed;
}

export function cardView(input: CardInput): CardView {
  const { ticket, runState, working, phase, nowSecs } = input;
  const ts = runState?.tickets[ticket.id];
  const base: CardView = {
    state: 'idle',
    line: null,
    spoken: 'Not started',
    idleChip: null,
    usageChip: null,
    elapsed: null,
    stepId: null,
    answerable: false,
  };

  if (ticket.status === 'superseded') {
    return { ...base, state: 'replaced', spoken: 'Replaced' };
  }
  if (ticket.status === 'verified') {
    const micro = ts?.cost_micro_usd ?? 0;
    const line = micro > 0 ? `Done · ${formatCost(micro / 1_000_000)}` : 'Done';
    return { ...base, state: 'done', line, spoken: line };
  }
  if (ticket.status === 'blocked') {
    const reason =
      runState?.needs_human?.[ticket.id] ??
      ts?.escalation?.reason ??
      'it needs a decision';
    const line = `Stuck: ${shortReason(reason).replace(/^./, (c) => c.toLowerCase())}`;
    return { ...base, state: 'failed', line, spoken: line, answerable: true };
  }
  if (ticket.status === 'awaiting_human') {
    const request = ts?.awaiting_request ? runState?.human_requests?.[ts.awaiting_request] : undefined;
    let line: string;
    let answerable = true;
    if (request?.kind === 'permission') line = 'Needs you: wants to run a command';
    else if (request?.kind === 'scope') line = 'Needs you: needs files outside its scope';
    else if (request) line = `Needs you: ${shortReason(request.title).replace(/^./, (c) => c.toLowerCase())}`;
    else if (ts?.awaiting_approval) line = 'Needs you: wants your approval';
    else {
      line = 'Needs you: your turn to build';
      answerable = false;
    }
    return { ...base, state: 'needs', line, spoken: line, answerable };
  }
  if (ts?.waiting_for_usage) {
    const resumes = formatResumeTime(ts.waiting_for_usage.resume_at_epoch_secs);
    return {
      ...base,
      state: 'usage',
      line: 'Waiting for usage',
      spoken: 'Waiting for usage',
      usageChip: ts.waiting_for_usage.resume_at_epoch_secs ? `resumes ${resumes}` : resumes,
    };
  }

  const step = working.find((w) => w.ticket_id === ticket.id);
  const inFlight = ticket.status === 'in_progress' || ticket.status === 'in_qa';
  if (step) {
    const words = sentence(stepWords(step.state_id));
    return {
      ...base,
      state: 'active',
      line: words,
      spoken: words,
      stepId: step.state_id,
      elapsed: step.since_epoch_secs > 0 ? formatElapsed(nowSecs - step.since_epoch_secs) : null,
    };
  }
  if (inFlight) {
    const words = stepWords(ticket.implementation_state);
    if (phase === 'paused' || phase === 'stopped' || phase === 'pausing') {
      return {
        ...base,
        state: 'paused',
        line: `Paused at: ${words}`,
        spoken: `Paused at ${words}`,
        stepId: ticket.implementation_state,
      };
    }
    return {
      ...base,
      state: 'active',
      line: sentence(words),
      spoken: sentence(words),
      stepId: ticket.implementation_state,
    };
  }

  // A queued ticket of a switched-off scope waits for the scope, whatever else it waits for.
  if (input.scopeOff && ticket.status === 'queued') {
    return {
      ...base,
      state: 'idle',
      idleChip: { text: SCOPE_OFF_WORDS, tone: 'wait', kind: 'scope' },
      spoken: 'Not started, its scope is switched off',
    };
  }

  // Idle: ready, or waiting for earlier tickets.
  const byId = new Map(input.tickets.map((t) => [t.id, t]));
  const open = ticket.depends_on.filter((id) => {
    const dep = byId.get(id);
    return dep && dep.status !== 'verified' && dep.status !== 'superseded';
  });
  let idleChip: CardView['idleChip'] = null;
  let spoken = 'Not started';
  if (open.length > 0) {
    const shown = open.slice(0, 2).join(', ') + (open.length > 2 ? '…' : '');
    idleChip = { text: `After ${shown}`, tone: 'wait' };
    spoken = `Not started, after ${shown}`;
  } else if (input.ready) {
    idleChip = { text: 'Ready', tone: 'ok' };
    spoken = 'Ready to start';
  }
  return { ...base, state: 'idle', idleChip, spoken };
}
