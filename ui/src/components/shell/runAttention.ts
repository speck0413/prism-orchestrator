// What waits for a person, worked out from the tickets and the run state. One function, used by
// the always-mounted app shell (header, bell, window title, status bar) and by the details list,
// so the counts can never disagree.
import {
  PLANNER_RESOLVABLE_KINDS,
  type ReleaseMilestone,
  type RunState,
  type Ticket,
} from '../../types/prism';

export interface AttentionItem {
  /** Ticket ID or `milestone:<id>`. */
  subject: string;
  label: string;
  reason: string;
  /** The refused command of a permission card (one click allows it). */
  permissionCommand?: string;
  /** What kind of request this is, so the Needs-you panel can build the right card. */
  kind: 'permission' | 'environment' | 'decision' | 'stuck' | 'spiral' | 'promotion' | 'milestone' | 'scope';
  /** A scope request: the paths asked for, the tier they would join and the scope's id. */
  scopePaths?: string[];
  scopeTier?: string;
  scopeId?: string;
  /** Every ticket the answer releases (the first one is `subject`). */
  tickets: string[];
}

export interface Attention {
  /** Tickets waiting on a person to do the work (the "Open it" kind). */
  waiting: Ticket[];
  /** Blocked work the planner can resolve itself: not a request for a person. */
  planner: AttentionItem[];
  /** Decisions and problems only a person can answer. */
  needsYou: AttentionItem[];
}

export function computeAttention(
  tickets: Ticket[],
  milestones: ReleaseMilestone[],
  runState: RunState | null,
): Attention {
  const waiting: Ticket[] = tickets.filter(
    (t) => t.status === 'awaiting_human' && !runState?.tickets[t.id]?.awaiting_request,
  );
  const planner: AttentionItem[] = [];
  const needsYou: AttentionItem[] = [];
  const needsHuman = runState?.needs_human ?? {};

  for (const ticket of tickets) {
    if (ticket.status !== 'blocked') continue;
    const escalation = runState?.tickets[ticket.id]?.escalation;
    if (escalation?.resolved) continue;
    const item: AttentionItem = {
      subject: ticket.id,
      label: `${ticket.id} — ${ticket.title}`,
      reason:
        needsHuman[ticket.id] ??
        escalation?.reason ??
        'This ticket is stuck and waits for a decision.',
      kind: escalation?.kind === 'spiral' || escalation?.kind === 'promotion' ? escalation.kind : 'stuck',
      tickets: [ticket.id],
    };
    const plannerCanTry =
      !(ticket.id in needsHuman) &&
      escalation !== null &&
      escalation !== undefined &&
      PLANNER_RESOLVABLE_KINDS.includes(escalation.kind);
    (plannerCanTry ? planner : needsYou).push(item);
  }
  // One entry per request for a person (an environment problem or a decision); answering it
  // through its first ticket releases every ticket with the same cause.
  for (const request of Object.values(runState?.human_requests ?? {})) {
    const first = request.tickets[0];
    if (!first) continue;
    const more = request.tickets.length > 1 ? ` +${request.tickets.length - 1}` : '';
    needsYou.push({
      subject: first,
      label: `${first}${more} — ${request.kind}`,
      reason: request.title,
      permissionCommand:
        request.kind === 'permission' ? (request.command ?? request.title) : undefined,
      kind: request.kind,
      scopePaths: request.kind === 'scope' ? request.paths : undefined,
      scopeTier: request.kind === 'scope' ? request.tier : undefined,
      scopeId: request.kind === 'scope' ? request.scope : undefined,
      tickets: request.tickets,
    });
  }
  for (const milestone of milestones) {
    const subject = `milestone:${milestone.id}`;
    const label = `Milestone ${milestone.version} — ${milestone.label}`;
    if (subject in needsHuman) {
      needsYou.push({ subject, label, reason: needsHuman[subject], kind: 'milestone', tickets: [] });
    } else {
      const replan = runState?.pending_milestone_replans?.find(
        (r) => r.milestone_id === milestone.id,
      );
      if (replan) planner.push({ subject, label, reason: replan.reason, kind: 'milestone', tickets: [] });
    }
  }
  return { waiting, planner, needsYou };
}

/** Requests for a person: what the bell, the title prefix and the header count. */
export function attentionCount(attention: Attention): number {
  return attention.needsYou.length + attention.waiting.length;
}

/** Agent pairs out of usage and still waited for. */
export function activeUsageWaits(runState: RunState | null) {
  return (runState?.waiting_for_usage ?? []).filter((w) => !w.gave_up);
}

/** The run paused because the spending cap was reached (the cap event came after the last start). */
export function isSpendCapReached(
  runState: RunState | null,
  runActive: boolean,
  costEnabled: boolean,
): boolean {
  return (
    costEnabled &&
    runState?.status === 'paused' &&
    !runActive &&
    (runState?.events ?? []).some((e) => e.event_type === 'spend_cap')
  );
}
