// The list behind the Needs-you panel: one entry per request for a person, in the order the
// header counts them. Pure, so the kinds and their wording can be tested without a browser.
import { plainText } from '../../markdown/plainText';
import type { BudgetRequest, RunControlStatus, RunState, StepRun, Ticket } from '../../types/prism';
import { activeUsageWaits, type Attention } from '../shell/runAttention';

export type RequestKind =
  | 'permission'
  | 'environment'
  | 'decision'
  | 'scope'
  | 'stuck'
  | 'spiral'
  | 'promotion'
  | 'milestone'
  | 'approval'
  | 'your-turn'
  | 'spend-cap'
  | 'budget'
  | 'pack_needs_approval'
  | 'pack_changed'
  | 'pack_failing'
  | 'other';

export interface NeedsRequest {
  /** Unique within the list; also the test id suffix of the card. */
  key: string;
  kind: RequestKind;
  /** The kind line: "Permission", "Stuck", "Your approval". */
  label: string;
  /** The question, as one sentence. */
  question: string;
  /** Supporting detail (why it is asked). */
  detail?: string;
  /** The command of a permission request. */
  command?: string;
  /** A scope request: the paths the agent needs, as one line, and the tier they would join. */
  scopePaths?: string[];
  scopeTier?: string;
  scopeId?: string;
  /** The ticket to open and to highlight (the first one of a group). */
  ticketId?: string;
  /** Every ticket the answer releases. */
  tickets: string[];
  /** Resolve subject: a ticket id or `milestone:<id>`. */
  subject?: string;
  /** The human gate's step. */
  gateStep?: string;
  /** Budget request id. */
  budgetRequest?: BudgetRequest;
  /** The ticket's runs, each with its log (promotion and spiral cards). */
  runs?: StepRun[];
}

export const KIND_LABEL: Record<RequestKind, string> = {
  permission: 'Permission',
  environment: 'Needs your help',
  decision: 'Your decision',
  scope: 'Scope too narrow',
  stuck: 'Stuck',
  spiral: 'Keeps failing',
  promotion: 'Stronger model',
  milestone: 'Milestone check',
  approval: 'Your approval',
  'your-turn': 'Your turn to build',
  'spend-cap': 'Spending',
  budget: 'Spending',
  pack_needs_approval: 'New add-on',
  pack_changed: 'Add-on changed',
  pack_failing: 'Add-on failing',
  other: 'Needs you',
};

export interface NeedsInput {
  attention: Attention;
  runState: RunState | null;
  status: RunControlStatus | null;
  spendCapReached: boolean;
  spentText: string;
  budgetRequests: BudgetRequest[];
  tickets: Ticket[];
}

/** Add-on packs that need a person: one card each, none without a pack. */
export function packRequests(runState: RunState | null): NeedsRequest[] {
  return Object.values(runState?.pack_alerts ?? {}).map((a) => ({
    key: `pack:${a.pack}`,
    kind: a.kind,
    label: KIND_LABEL[a.kind],
    question:
      a.kind === 'pack_needs_approval'
        ? `The add-on ${a.pack} ${a.version} needs your approval before it can help`
        : a.kind === 'pack_changed'
          ? `The add-on ${a.pack} changed since you approved it`
          : `The add-on ${a.pack} keeps failing`,
    detail:
      a.kind === 'pack_failing'
        ? `${a.detail || 'It gave no usable answer three times.'} The build carries on with PRISM's own defaults.`
        : `Until you approve it, the build carries on as if it were not installed. It lives in ${a.detail}.`,
    tickets: [],
    subject: a.pack,
  }));
}

function ticketName(tickets: Ticket[], id: string): string {
  const t = tickets.find((x) => x.id === id);
  return t ? `${id} (${t.title})` : id;
}

export function buildNeedsRequests(input: NeedsInput): NeedsRequest[] {
  const { attention, runState, status, tickets } = input;
  const out: NeedsRequest[] = [];
  const covered = new Set<string>();
  for (const item of attention.needsYou) {
    covered.add(item.subject);
    item.tickets.forEach((t) => covered.add(t));
    const first = item.tickets[0] ?? item.subject;
    const base = {
      key: `needs:${item.subject}`,
      tickets: item.tickets,
      subject: item.subject,
      ticketId: item.kind === 'milestone' ? undefined : first,
    };
    if (item.kind === 'permission') {
      out.push({
        ...base,
        kind: 'permission',
        label: KIND_LABEL.permission,
        question: `${ticketName(tickets, first)} wants to run a command`,
        command: item.permissionCommand,
        detail: item.reason,
      });
    } else if (item.kind === 'scope') {
      const paths = (item.scopePaths ?? []).join(', ');
      const verb = item.scopeTier === 'change' ? 'change' : 'read';
      out.push({
        ...base,
        kind: 'scope',
        label: KIND_LABEL.scope,
        question: `${ticketName(tickets, first)} needs files outside its scope`,
        detail: `It asks to ${verb} ${paths || 'files outside the scope'}${
          item.scopeId ? ` (scope ${item.scopeId})` : ''
        }. Widening the scope adds them to it; keeping it narrow tells the agent to work within it.`,
        command: paths,
        scopePaths: item.scopePaths,
        scopeTier: item.scopeTier,
        scopeId: item.scopeId,
      });
    } else if (item.kind === 'milestone') {
      out.push({
        ...base,
        kind: 'milestone',
        label: KIND_LABEL.milestone,
        question: `${item.label.split(' — ')[0]} did not pass its try-out`,
        detail: item.reason,
      });
    } else if (item.kind === 'stuck') {
      out.push({
        ...base,
        kind: 'stuck',
        label: KIND_LABEL.stuck,
        question: `${ticketName(tickets, first)} could not pass its checks`,
        detail: item.reason,
      });
    } else if (item.kind === 'spiral') {
      out.push({
        ...base,
        kind: 'spiral',
        label: KIND_LABEL.spiral,
        question: `${ticketName(tickets, first)} failed the same step again and again`,
        detail: item.reason,
        runs: runState?.tickets[first]?.runs ?? [],
      });
    } else if (item.kind === 'promotion') {
      const model = runState?.tickets[first]?.pending_promotion?.to_pair.model;
      out.push({
        ...base,
        kind: 'promotion',
        label: KIND_LABEL.promotion,
        question: `Promote ${ticketName(tickets, first)} to ${model ?? 'a stronger model'}?`,
        detail: item.reason,
        runs: runState?.tickets[first]?.runs ?? [],
      });
    } else {
      out.push({
        ...base,
        kind: item.kind,
        label: KIND_LABEL[item.kind],
        question: plainText(item.reason),
        detail: item.tickets.length > 1 ? `Affects ${item.tickets.join(', ')}.` : undefined,
      });
    }
  }
  for (const ticket of attention.waiting) {
    covered.add(ticket.id);
    const gate = runState?.tickets[ticket.id]?.awaiting_approval ?? null;
    if (gate) {
      out.push({
        key: `gate:${ticket.id}`,
        kind: 'approval',
        label: KIND_LABEL.approval,
        question: `${ticketName(tickets, ticket.id)} is ready for your approval`,
        detail: `It stopped at the step ${gate}. Approve it to let it continue, or send it back with a note.`,
        ticketId: ticket.id,
        tickets: [ticket.id],
        subject: ticket.id,
        gateStep: gate,
      });
    } else {
      out.push({
        key: `turn:${ticket.id}`,
        kind: 'your-turn',
        label: KIND_LABEL['your-turn'],
        question: `You said you would build ${ticketName(tickets, ticket.id)}`,
        detail: 'Open it to see where to work and to submit.',
        ticketId: ticket.id,
        tickets: [ticket.id],
        subject: ticket.id,
      });
    }
  }
  if (input.spendCapReached) {
    out.push({
      key: 'spend-cap',
      kind: 'spend-cap',
      label: KIND_LABEL['spend-cap'],
      question: 'The build reached its spending cap',
      detail: input.spentText,
      tickets: [],
    });
  }
  for (const request of input.budgetRequests) {
    out.push({
      key: `budget:${request.id}`,
      kind: 'budget',
      label: KIND_LABEL.budget,
      question: `${request.requested_by} asks for a cap of ${
        request.proposed_usd === -1 ? 'unlimited' : `$${request.proposed_usd}`
      }`,
      detail: request.reason,
      tickets: [],
      budgetRequest: request,
    });
  }
  out.push(...packRequests(runState));
  // Whatever the run itself reports as waiting for a person and nothing above explains
  // (for example an acceptance decision): the header counts it, so the panel lists it.
  for (const id of [
    ...(status?.waiting_subjects ?? []),
    ...(status?.awaiting_human ?? []),
    ...(status?.awaiting_approval ?? []),
  ]) {
    if (covered.has(id)) continue;
    const joined = Object.values(runState?.human_requests ?? {}).some((r) => r.tickets.includes(id));
    if (joined || runState?.tickets[id]?.awaiting_request) continue;
    covered.add(id);
    const isTicket = tickets.some((t) => t.id === id);
    out.push({
      key: `other:${id}`,
      kind: 'other',
      label: KIND_LABEL.other,
      question: isTicket ? `${ticketName(tickets, id)} waits for you` : `${id} waits for your answer`,
      ticketId: isTicket ? id : undefined,
      tickets: isTicket ? [id] : [],
    });
  }
  return out;
}

/** Usage waits grouped for the "Waiting for usage" disclosure (not requests). */
export function usageWaitRows(runState: RunState | null) {
  return activeUsageWaits(runState);
}

/** The request card that belongs to a ticket (for "Answer" on a board card). */
export function requestKeyForTicket(list: NeedsRequest[], ticketId: string): string | null {
  return list.find((r) => r.tickets.includes(ticketId) || r.subject === ticketId)?.key ?? null;
}
