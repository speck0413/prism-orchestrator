// What the Details panel asks of a person, worked out from the same request list the Needs-you
// panel shows. Pure, so each ticket state can be checked without a browser.
import type { EscalationRecord, Ticket } from '../types/prism';
import { stepWords } from '../utils/words';
import { KIND_LABEL, type NeedsRequest } from './panels/needsYouModel';

/** Kinds that have a card of their own in Details; the rest are shown by other sections. */
const CARD_KINDS: NeedsRequest['kind'][] = ['permission', 'environment', 'decision', 'scope', 'stuck', 'spiral', 'promotion', 'milestone', 'approval'];

export function detailsRequest(
  ticket: Ticket,
  requests: NeedsRequest[],
  escalation: EscalationRecord | null,
): NeedsRequest | null {
  const found = requests.find(
    (r) => CARD_KINDS.includes(r.kind) && (r.tickets.includes(ticket.id) || r.subject === ticket.id),
  );
  const escalated = escalation?.kind === 'escalate_to_planning';
  if (found) {
    if (found.kind === 'approval' && found.gateStep) {
      return {
        ...found,
        detail: `It paused while ${stepWords(found.gateStep)}. Approve it to let it continue, or send it back with a note.`,
      };
    }
    if (found.kind === 'stuck' && escalated) return { ...found, label: 'Escalated to planning' };
    return found;
  }
  // Blocked work the planner can resolve itself is not on the Needs-you list, but this ticket
  // still offers the person a way to unblock it.
  const unresolved = escalation !== null && !escalation.resolved;
  if (ticket.status === 'blocked' || unresolved) {
    return {
      key: `needs:${ticket.id}`,
      kind: 'stuck',
      label: escalated ? 'Escalated to planning' : KIND_LABEL.stuck,
      question: `${ticket.id} could not pass its checks`,
      detail:
        escalation?.reason ?? 'This ticket is stuck and waits for a decision or an updated plan.',
      ticketId: ticket.id,
      tickets: [ticket.id],
      subject: ticket.id,
    };
  }
  return null;
}
